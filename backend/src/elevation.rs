//! Dénivelé : l'altitude du terrain le long du tracé à pied et à vélo.
//!
//! Valhalla la donne (`/height`) à partir des tuiles d'altitude installées
//! avec sa carte. On échantillonne chaque morceau dessiné tous les 30 m, on
//! lisse un peu (le modèle de terrain voit aussi les arbres et les toits), et
//! on ne compte une montée qu'au-delà de quelques mètres. En voiture et en
//! train, le dénivelé ne dit rien de nos efforts, et les tunnels le
//! fausseraient : seuls la marche et le vélo comptent.
//!
//! Chaque morceau n'est demandé qu'une fois : le résultat est gardé dans la
//! base (`piece_climbs`), sous une empreinte de ses positions.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use chrono::NaiveDate;
use sqlx::SqlitePool;
use tokio::sync::Notify;

use crate::db::now_ms;
use crate::track::{Mode, Piece, PublicTrack, RawPoint, haversine_m};

/// À changer quand le calcul change : les résultats gardés sont recalculés.
pub const CLIMB_VERSION: i64 = 1;
/// Un échantillon d'altitude tous les…
const STEP_M: f64 = 30.0;
/// Moyenne glissante sur autant d'échantillons (≈ 150 m).
const SMOOTH: usize = 5;
/// Une montée ou une descente ne compte qu'à partir de…
const THRESHOLD_M: f64 = 4.0;
/// Valhalla sans altitudes (pas encore installées) : on réessaie plus tard.
const UNAVAILABLE_RETRY: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Climb {
    pub up_m: f64,
    pub down_m: f64,
}

/// Le dénivelé de ce morceau compte-t-il ?
pub fn counts(piece: &Piece) -> bool {
    !piece.gap && matches!(piece.mode, Some(Mode::Foot | Mode::Bike))
}

/// Empreinte des positions d'un morceau dessiné (FNV-1a, 64 bits).
pub fn piece_key(points: &[RawPoint]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in points {
        for v in [p.lat, p.lon] {
            for b in ((v * 1e6).round() as i64).to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    format!("{h:016x}:{}", points.len())
}

/// Des positions régulièrement espacées le long du morceau, extrémités
/// comprises.
pub fn resample(points: &[RawPoint], step_m: f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    let Some(first) = points.first() else {
        return out;
    };
    out.push((first.lat, first.lon));
    // Distance parcourue depuis le dernier échantillon.
    let mut since = 0.0;
    for w in points.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let len = haversine_m(a.lat, a.lon, b.lat, b.lon);
        let mut at = step_m - since;
        while at < len {
            let f = at / len;
            out.push((a.lat + (b.lat - a.lat) * f, a.lon + (b.lon - a.lon) * f));
            at += step_m;
        }
        since = (since + len) % step_m;
    }
    let last = points.last().unwrap();
    if points.len() > 1 && out.last() != Some(&(last.lat, last.lon)) {
        out.push((last.lat, last.lon));
    }
    out
}

/// Mètres montés et descendus le long de ces altitudes.
pub fn climb(heights: &[f64]) -> Climb {
    let mut c = Climb::default();
    if heights.is_empty() {
        return c;
    }
    let half = SMOOTH / 2;
    let smooth: Vec<f64> = (0..heights.len())
        .map(|i| {
            let w = &heights[i.saturating_sub(half)..(i + half + 1).min(heights.len())];
            w.iter().sum::<f64>() / w.len() as f64
        })
        .collect();
    // On part du dernier point de référence ; on ne bouge la référence qu'une
    // fois l'écart franchi.
    let mut reference = smooth[0];
    for &h in &smooth[1..] {
        if h - reference >= THRESHOLD_M {
            c.up_m += h - reference;
            reference = h;
        } else if reference - h >= THRESHOLD_M {
            c.down_m += reference - h;
            reference = h;
        }
    }
    c
}

/// Un morceau dont il faut encore l'altitude.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub key: String,
    pub shape: Vec<(f64, f64)>,
}

/// Les mètres montés chaque jour (morceaux déjà connus), et les morceaux
/// encore à demander.
pub fn per_day(
    track: &PublicTrack,
    known: &HashMap<String, Climb>,
) -> (BTreeMap<NaiveDate, f64>, Vec<Wanted>) {
    let mut days = BTreeMap::new();
    let mut wanted = Vec::new();
    let mut seen = HashSet::new();
    for day in &track.days {
        for piece in day.pieces.iter().filter(|p| counts(p)) {
            let key = piece_key(&piece.points);
            match known.get(&key) {
                Some(c) => *days.entry(day.date).or_insert(0.0) += c.up_m,
                None => {
                    if seen.insert(key.clone()) {
                        wanted.push(Wanted {
                            key,
                            shape: resample(&piece.points, STEP_M),
                        });
                    }
                }
            }
        }
    }
    (days, wanted)
}

// ---------------------------------------------------------------------------
// Valhalla

#[derive(serde::Deserialize)]
struct HeightResponse {
    height: Vec<Option<f64>>,
}

/// L'altitude de chaque position (None : pas de données là).
pub async fn heights(
    client: &reqwest::Client,
    url: &str,
    shape: &[(f64, f64)],
) -> anyhow::Result<Vec<Option<f64>>> {
    let body = serde_json::json!({
        "shape": shape.iter().map(|&(lat, lon)| serde_json::json!({"lat": lat, "lon": lon}))
            .collect::<Vec<_>>(),
        "height_precision": 1,
    });
    let resp = client
        .post(format!("{}/height", url.trim_end_matches('/')))
        .json(&body)
        .send()
        .await?
        .error_for_status()?;
    let r: HeightResponse = resp.json().await?;
    anyhow::ensure!(
        r.height.len() == shape.len(),
        "valhalla: {} heights for {} positions",
        r.height.len(),
        shape.len()
    );
    Ok(r.height)
}

/// Les morceaux sans aucune donnée d'altitude, quand Valhalla en a ailleurs
/// (à l'étranger, en mer) : ils comptent pour zéro.
enum Outcome {
    Climb(Climb),
    NoData,
}

async fn measure(client: &reqwest::Client, url: &str, w: &Wanted) -> anyhow::Result<Outcome> {
    let h: Vec<f64> = heights(client, url, &w.shape)
        .await?
        .into_iter()
        .flatten()
        .collect();
    Ok(if h.is_empty() {
        Outcome::NoData
    } else {
        Outcome::Climb(climb(&h))
    })
}

// ---------------------------------------------------------------------------
// État partagé et tâche de fond

pub struct Climbs {
    pub url: Option<String>,
    pub known: RwLock<HashMap<String, Climb>>,
    pending: Mutex<Vec<Wanted>>,
    notify: Notify,
}

impl Climbs {
    pub fn new(url: Option<String>) -> Self {
        Climbs {
            url: url.filter(|u| !u.trim().is_empty()),
            known: RwLock::new(HashMap::new()),
            pending: Mutex::new(Vec::new()),
            notify: Notify::new(),
        }
    }

    /// Charge les résultats déjà calculés.
    pub async fn load(&self, db: &SqlitePool) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM piece_climbs WHERE version != ?")
            .bind(CLIMB_VERSION)
            .execute(db)
            .await?;
        let rows: Vec<(String, f64, f64)> =
            sqlx::query_as("SELECT key, up_m, down_m FROM piece_climbs")
                .fetch_all(db)
                .await?;
        let mut known = self.known.write().unwrap();
        for (key, up_m, down_m) in rows {
            known.insert(key, Climb { up_m, down_m });
        }
        Ok(())
    }

    /// Demande l'altitude de ces morceaux (en arrière-plan).
    pub fn request(&self, wanted: Vec<Wanted>) {
        if self.url.is_none() || wanted.is_empty() {
            return;
        }
        *self.pending.lock().unwrap() = wanted;
        self.notify.notify_one();
    }

    async fn store(&self, db: &SqlitePool, key: &str, c: Climb) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO piece_climbs (key, up_m, down_m, version, created_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(key)
        .bind(c.up_m)
        .bind(c.down_m)
        .bind(CLIMB_VERSION)
        .bind(now_ms())
        .execute(db)
        .await?;
        self.known.write().unwrap().insert(key.to_owned(), c);
        Ok(())
    }

    /// Mesure les morceaux en attente ; rend le nombre de morceaux mesurés.
    /// Une erreur si Valhalla n'a d'altitude pour aucun d'eux : ses tuiles
    /// d'altitude ne sont sans doute pas installées.
    pub async fn process(
        &self,
        db: &SqlitePool,
        client: &reqwest::Client,
    ) -> anyhow::Result<usize> {
        let Some(url) = self.url.as_deref() else {
            return Ok(0);
        };
        let wanted: Vec<Wanted> = {
            let pending = std::mem::take(&mut *self.pending.lock().unwrap());
            let known = self.known.read().unwrap();
            pending
                .into_iter()
                .filter(|w| !known.contains_key(&w.key))
                .collect()
        };
        let mut measured = Vec::new();
        let mut no_data = Vec::new();
        for w in &wanted {
            match measure(client, url, w).await? {
                Outcome::Climb(c) => measured.push((&w.key, c)),
                Outcome::NoData => no_data.push(&w.key),
            }
        }
        if measured.is_empty() && !no_data.is_empty() {
            anyhow::bail!("valhalla has no terrain heights here");
        }
        for (key, c) in &measured {
            self.store(db, key, *c).await?;
        }
        for key in &no_data {
            self.store(db, key, Climb::default()).await?;
        }
        Ok(measured.len() + no_data.len())
    }
}

/// Lance la tâche de fond, si Valhalla est configuré. `on_update` est appelé
/// quand de nouveaux dénivelés sont prêts (pour vider le cache des
/// statistiques).
pub fn spawn(
    climbs: std::sync::Arc<Climbs>,
    db: SqlitePool,
    on_update: impl Fn() + Send + 'static,
) {
    if climbs.url.is_none() {
        return;
    }
    tokio::spawn(async move {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .expect("http client");
        loop {
            tokio::select! {
                _ = climbs.notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(600)) => {}
            }
            match climbs.process(&db, &client).await {
                Ok(0) => {}
                Ok(n) => {
                    tracing::info!(pieces = n, "track climbs measured");
                    on_update();
                }
                Err(e) => {
                    tracing::warn!("terrain heights unavailable: {e:#}");
                    tokio::time::sleep(UNAVAILABLE_RETRY).await;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(lat: f64, lon: f64) -> RawPoint {
        RawPoint {
            recorded_at: 0,
            lat,
            lon,
            accuracy: None,
            altitude: None,
            speed: None,
            activity: None,
        }
    }

    #[test]
    fn resample_every_30_m() {
        // ≈ 111 m vers le nord, puis ≈ 111 m de plus.
        let points = [pt(45.0, 5.0), pt(45.001, 5.0), pt(45.002, 5.0)];
        let s = resample(&points, 30.0);
        assert_eq!(s.first(), Some(&(45.0, 5.0)));
        assert_eq!(s.last(), Some(&(45.002, 5.0)));
        // 0, 30, 60… 210, puis la fin (≈ 222 m).
        assert_eq!(s.len(), 9);
        for w in s.windows(2).take(7) {
            let d = haversine_m(w[0].0, w[0].1, w[1].0, w[1].1);
            assert!((d - 30.0).abs() < 0.5, "{d}");
        }
        assert_eq!(resample(&[pt(45.0, 5.0)], 30.0).len(), 1);
    }

    #[test]
    fn a_steady_climb_counts_fully() {
        // 0 à 300 m, régulièrement, puis redescente à 100 m.
        let mut h: Vec<f64> = (0..=100).map(|i| i as f64 * 3.0).collect();
        h.extend((0..=50).map(|i| 300.0 - i as f64 * 4.0));
        let c = climb(&h);
        assert!((c.up_m - 300.0).abs() < 10.0, "{c:?}");
        assert!((c.down_m - 200.0).abs() < 10.0, "{c:?}");
    }

    #[test]
    fn noise_on_the_flat_does_not_count() {
        // Plat, à ± 3 m (arbres, toits) : rien.
        let h: Vec<f64> = (0..300)
            .map(|i| 150.0 + [0.0, 3.0, -2.0, 3.0, -3.0, 1.0][i % 6])
            .collect();
        let c = climb(&h);
        assert!(c.up_m < 5.0, "{c:?}");
    }

    #[test]
    fn only_foot_and_bike_count() {
        let piece = |mode, gap| Piece {
            mode,
            gap,
            points: vec![pt(45.0, 5.0), pt(45.01, 5.0)],
        };
        assert!(counts(&piece(Some(Mode::Foot), false)));
        assert!(counts(&piece(Some(Mode::Bike), false)));
        assert!(!counts(&piece(Some(Mode::Vehicle), false)));
        assert!(!counts(&piece(Some(Mode::Train), false)));
        assert!(!counts(&piece(Some(Mode::Foot), true)));
        assert!(!counts(&piece(None, false)));
    }

    #[test]
    fn keys_follow_the_positions() {
        let a = [pt(45.0, 5.0), pt(45.01, 5.0)];
        let b = [pt(45.0, 5.0), pt(45.01, 5.000001)];
        assert_eq!(piece_key(&a), piece_key(&a.clone()));
        assert_ne!(piece_key(&a), piece_key(&b));
    }
}
