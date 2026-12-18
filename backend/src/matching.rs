//! Tracé qui suit les chemins : chaque morceau entre deux positions est
//! recalé sur les rues, routes et sentiers d'OpenStreetMap par Valhalla
//! (installé sur le même serveur, rien ne sort). Quand aucun chemin ne colle
//! (hors-piste, chemin absent de la carte, détour absurde, train), le
//! morceau reste en ligne droite.
//!
//! Le recalage se fait en arrière-plan, une fois par morceau ; le résultat est
//! gardé dans la base (`matched_legs`). Sans Valhalla, ou s'il est en panne,
//! le site affiche les lignes droites comme avant.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;
use sqlx::SqlitePool;
use tokio::sync::Notify;

use crate::db::now_ms;
use crate::track::{Activity, RawPoint, haversine_m};

/// Change quand les règles changent : les anciens résultats sont recalculés.
pub const MATCH_VERSION: i64 = 1;

/// Rayon de recherche d'un chemin autour d'une position (mètres). Au-delà, la
/// position est « hors chemin ».
const SEARCH_RADIUS_M: f64 = 50.0;
/// Précision GPS supposée pour le recalage (mètres).
const GPS_ACCURACY_M: f64 = 20.0;
/// Écart accepté entre un point GPS et sa position recalée : deux fois la
/// précision annoncée par le téléphone, entre ces bornes. Plus loin, Valhalla
/// a choisi une autre rue (souvent à un demi-tour) : ligne droite.
const MIN_OFFSET_M: f64 = 25.0;
/// Un chemin trouvé plus long que ça est un détour absurde : la carte ne
/// connaît pas le passage pris (sentier absent, champ, plage…).
const DETOUR_RATIO: f64 = 1.8;
const DETOUR_SLACK_M: f64 = 150.0;
/// Morceaux trop courts pour valoir la peine, ou trop longs pour deviner par
/// où on est passé (trou d'enregistrement).
const MIN_LEG_M: f64 = 20.0;
const MAX_LEG_M: f64 = 5_000.0;
/// Au-delà (≈ 160 km/h), c'est un train ou un avion : ligne droite.
const MAX_SPEED_MPS: f64 = 45.0;
/// Positions envoyées à Valhalla en une fois, et distance (Valhalla refuse
/// plus de 200 km par demande).
const MAX_RUN_POINTS: usize = 400;
const MAX_RUN_M: f64 = 100_000.0;

// ---------------------------------------------------------------------------
// Résultats

/// Un morceau recalé : sa clé et son chemin (None : ligne droite).
pub type LegResult = (String, Option<Vec<(f64, f64)>>);

/// Identifiant d'un morceau : ses deux extrémités, exactement.
pub fn leg_key(a: &RawPoint, b: &RawPoint) -> String {
    format!(
        "{}:{:.6}:{:.6}>{}:{:.6}:{:.6}",
        a.recorded_at, a.lat, a.lon, b.recorded_at, b.lat, b.lon
    )
}

/// Un morceau entre deux positions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Leg<'a> {
    /// Pas encore recalé.
    Unknown,
    /// Pas de chemin : ligne droite.
    Straight,
    /// Le chemin, des positions recalées de A à B (incluses).
    Path(&'a [(f64, f64)]),
}

/// Les morceaux déjà recalés, gardés en mémoire.
#[derive(Default)]
pub struct Paths {
    /// Faux si Valhalla n'est pas configuré : tout est en ligne droite.
    pub enabled: bool,
    legs: HashMap<String, Option<Vec<(f64, f64)>>>,
}

impl Paths {
    pub fn leg(&self, a: &RawPoint, b: &RawPoint) -> Leg<'_> {
        if !self.enabled {
            return Leg::Straight;
        }
        match self.legs.get(&leg_key(a, b)) {
            None => Leg::Unknown,
            Some(None) => Leg::Straight,
            Some(Some(path)) => Leg::Path(path),
        }
    }

    /// Longueur d'un morceau : celle du chemin s'il est connu.
    pub fn leg_length_m(&self, a: &RawPoint, b: &RawPoint) -> f64 {
        match self.leg(a, b) {
            Leg::Path(path) => path_length_m(path),
            _ => haversine_m(a.lat, a.lon, b.lat, b.lon),
        }
    }

    /// Longueur d'une suite de positions, chemins compris.
    pub fn length_m(&self, points: &[RawPoint]) -> f64 {
        points
            .windows(2)
            .map(|w| self.leg_length_m(&w[0], &w[1]))
            .sum()
    }

    pub fn insert(&mut self, key: String, path: Option<Vec<(f64, f64)>>) {
        self.legs.insert(key, path);
    }

    fn contains(&self, key: &str) -> bool {
        self.legs.contains_key(key)
    }
}

pub fn path_length_m(path: &[(f64, f64)]) -> f64 {
    path.windows(2)
        .map(|w| haversine_m(w[0].0, w[0].1, w[1].0, w[1].1))
        .sum()
}

// ---------------------------------------------------------------------------
// Encodage « polyline » (précision 6), comme Valhalla : compact en base.

pub fn encode_polyline(path: &[(f64, f64)]) -> String {
    let mut out = String::new();
    let (mut plat, mut plon) = (0i64, 0i64);
    for &(lat, lon) in path {
        let (ilat, ilon) = ((lat * 1e6).round() as i64, (lon * 1e6).round() as i64);
        for d in [ilat - plat, ilon - plon] {
            let mut v = if d < 0 { !(d << 1) } else { d << 1 } as u64;
            while v >= 0x20 {
                out.push(char::from((((v & 0x1f) | 0x20) + 63) as u8));
                v >>= 5;
            }
            out.push(char::from((v + 63) as u8));
        }
        (plat, plon) = (ilat, ilon);
    }
    out
}

pub fn decode_polyline(s: &str) -> Option<Vec<(f64, f64)>> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let (mut lat, mut lon) = (0i64, 0i64);
    let mut out = Vec::new();
    while i < bytes.len() {
        let mut next = || -> Option<i64> {
            let (mut result, mut shift) = (0u64, 0);
            loop {
                let b = u64::from(*bytes.get(i)?).checked_sub(63)?;
                i += 1;
                result |= (b & 0x1f) << shift;
                shift += 5;
                if b < 0x20 {
                    break;
                }
                if shift > 60 {
                    return None;
                }
            }
            let v = (result >> 1) as i64;
            Some(if result & 1 == 1 { !v } else { v })
        };
        lat += next()?;
        lon += next()?;
        out.push((lat as f64 / 1e6, lon as f64 / 1e6));
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Préparation : quels morceaux envoyer, ensemble, avec quel moyen de transport

/// Moyen de transport, pour choisir les chemins possibles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Costing {
    Pedestrian,
    Bicycle,
    Auto,
}

impl Costing {
    fn name(self) -> &'static str {
        match self {
            Self::Pedestrian => "pedestrian",
            Self::Bicycle => "bicycle",
            Self::Auto => "auto",
        }
    }
}

/// Le moyen de transport d'un morceau, ou None s'il reste en ligne droite
/// sans même demander (trop court, trop long, trop rapide).
pub fn costing(a: &RawPoint, b: &RawPoint) -> Option<Costing> {
    let d = haversine_m(a.lat, a.lon, b.lat, b.lon);
    if !(MIN_LEG_M..=MAX_LEG_M).contains(&d) {
        return None;
    }
    let dt = (b.recorded_at - a.recorded_at) as f64 / 1000.0;
    let speed = d / dt.max(1.0);
    if speed > MAX_SPEED_MPS {
        return None;
    }
    Some(match b.activity.or(a.activity) {
        Some(Activity::Walking | Activity::Running) => Costing::Pedestrian,
        Some(Activity::Cycling) => Costing::Bicycle,
        Some(Activity::Vehicle) => Costing::Auto,
        Some(Activity::Still) | None => {
            if speed < 2.5 {
                Costing::Pedestrian
            } else if speed < 7.0 {
                Costing::Bicycle
            } else {
                Costing::Auto
            }
        }
    })
}

/// Une suite de positions consécutives, recalées ensemble (le recalage
/// s'appuie sur les positions voisines pour choisir le bon chemin).
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub costing: Costing,
    pub points: Vec<RawPoint>,
}

/// Regroupe les morceaux en suites ; ceux qui restent en ligne droite d'office
/// sont rendus à part.
pub fn plan(legs: &[(RawPoint, RawPoint)]) -> (Vec<Run>, Vec<String>) {
    let mut runs: Vec<Run> = Vec::new();
    let mut straight = Vec::new();
    let mut open = false;
    let mut run_m = 0.0;
    for (a, b) in legs {
        let Some(c) = costing(a, b) else {
            straight.push(leg_key(a, b));
            open = false;
            continue;
        };
        let d = haversine_m(a.lat, a.lon, b.lat, b.lon);
        match runs.last_mut() {
            Some(run)
                if open
                    && run.costing == c
                    && run.points.last() == Some(a)
                    && run.points.len() < MAX_RUN_POINTS
                    && run_m + d <= MAX_RUN_M =>
            {
                run.points.push(*b);
                run_m += d;
            }
            _ => {
                runs.push(Run {
                    costing: c,
                    points: vec![*a, *b],
                });
                run_m = d;
            }
        }
        open = true;
    }
    (runs, straight)
}

// ---------------------------------------------------------------------------
// Lecture de la réponse de Valhalla (trace_attributes)

#[derive(Debug, Deserialize)]
pub struct TraceResponse {
    pub shape: String,
    #[serde(default)]
    pub edges: Vec<Edge>,
    #[serde(default)]
    pub matched_points: Vec<MatchedPoint>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Edge {
    pub begin_shape_index: usize,
    pub end_shape_index: usize,
}

#[derive(Debug, Deserialize)]
pub struct MatchedPoint {
    pub lat: f64,
    pub lon: f64,
    #[serde(rename = "type")]
    pub kind: String,
    pub edge_index: Option<usize>,
    pub distance_along_edge: Option<f64>,
    pub distance_from_trace_point: Option<f64>,
}

impl MatchedPoint {
    /// Arête et fraction parcourue, si la position est sur un chemin.
    fn position(&self, edges: &[Edge]) -> Option<(usize, f64)> {
        if self.kind == "unmatched" {
            return None;
        }
        let e = self.edge_index.filter(|&e| e < edges.len())?;
        let offset = self.distance_from_trace_point.unwrap_or(0.0);
        (offset <= SEARCH_RADIUS_M).then_some((e, self.distance_along_edge?.clamp(0.0, 1.0)))
    }
}

/// Le chemin entre deux positions recalées, extrait du tracé complet.
pub fn slice(
    shape: &[(f64, f64)],
    edges: &[Edge],
    a: &MatchedPoint,
    b: &MatchedPoint,
) -> Option<Vec<(f64, f64)>> {
    let (ea, fa) = a.position(edges)?;
    let (eb, fb) = b.position(edges)?;
    if (eb, fb) < (ea, fa) {
        return None; // marche arrière : pas un chemin
    }
    // Arêtes contiguës seulement (sinon le recalage s'est interrompu).
    if (ea..eb).any(|e| edges[e].end_shape_index != edges[e + 1].begin_shape_index) {
        return None;
    }
    let mut out = vec![(a.lat, a.lon)];
    for (e, edge) in edges.iter().enumerate().take(eb + 1).skip(ea) {
        let verts = shape.get(edge.begin_shape_index..=edge.end_shape_index)?;
        let total = path_length_m(verts);
        let mut along = 0.0;
        for w in verts.windows(2) {
            along += haversine_m(w[0].0, w[0].1, w[1].0, w[1].1);
            let f = if total > 0.0 { along / total } else { 1.0 };
            if (e > ea || f > fa) && (e < eb || f < fb) {
                out.push(w[1]);
            }
        }
    }
    out.push((b.lat, b.lon));
    out.dedup();
    (out.len() >= 2).then_some(out)
}

/// Le chemin entre deux positions, s'il est crédible.
pub fn decide(
    shape: &[(f64, f64)],
    edges: &[Edge],
    a: &MatchedPoint,
    b: &MatchedPoint,
) -> Option<Vec<(f64, f64)>> {
    let path = slice(shape, edges, a, b)?;
    let straight = haversine_m(a.lat, a.lon, b.lat, b.lon);
    let allowed = (straight * DETOUR_RATIO).max(straight + DETOUR_SLACK_M);
    (path_length_m(&path) <= allowed).then_some(path)
}

/// Écart maximal entre un point GPS et sa position recalée.
fn max_offset_m(p: &RawPoint) -> f64 {
    (2.0 * p.accuracy.unwrap_or(GPS_ACCURACY_M)).clamp(MIN_OFFSET_M, SEARCH_RADIUS_M)
}

/// Les chemins de chaque morceau d'une suite (None : ligne droite).
pub fn legs_of(run: &Run, resp: &TraceResponse) -> Vec<LegResult> {
    let shape = decode_polyline(&resp.shape).unwrap_or_default();
    let matched = &resp.matched_points;
    let near = |m: &MatchedPoint, p: &RawPoint| {
        m.distance_from_trace_point.unwrap_or(0.0) <= max_offset_m(p)
    };
    run.points
        .windows(2)
        .enumerate()
        .map(|(i, w)| {
            let path = match (matched.get(i), matched.get(i + 1)) {
                (Some(a), Some(b))
                    if matched.len() == run.points.len() && near(a, &w[0]) && near(b, &w[1]) =>
                {
                    decide(&shape, &resp.edges, a, b)
                }
                _ => None,
            };
            (leg_key(&w[0], &w[1]), path)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Appel à Valhalla

pub enum CallError {
    /// Valhalla refuse ces positions (aucun chemin) : ligne droite.
    Rejected(String),
    /// Valhalla injoignable ou en panne : on réessaiera plus tard.
    Unavailable(anyhow::Error),
}

pub fn request_body(run: &Run) -> serde_json::Value {
    let shape: Vec<_> = run
        .points
        .iter()
        .map(|p| json!({ "lat": p.lat, "lon": p.lon }))
        .collect();
    json!({
        "shape": shape,
        "costing": run.costing.name(),
        // Sentiers de montagne compris, pas seulement les promenades.
        "costing_options": { "pedestrian": { "max_hiking_difficulty": 6 } },
        "shape_match": "map_snap",
        "trace_options": {
            "search_radius": SEARCH_RADIUS_M,
            "gps_accuracy": GPS_ACCURACY_M,
            "breakage_distance": MAX_LEG_M,
        },
        "filters": {
            "attributes": [
                "shape",
                "matched.point", "matched.type", "matched.edge_index",
                "matched.distance_along_edge", "matched.distance_from_trace_point",
                "edge.begin_shape_index", "edge.end_shape_index",
            ],
            "action": "include",
        },
    })
}

pub async fn call(
    client: &reqwest::Client,
    url: &str,
    run: &Run,
) -> Result<TraceResponse, CallError> {
    let resp = client
        .post(format!("{}/trace_attributes", url.trim_end_matches('/')))
        .json(&request_body(run))
        .send()
        .await
        .map_err(|e| CallError::Unavailable(e.into()))?;
    let status = resp.status();
    if status.is_client_error() {
        let text = resp.text().await.unwrap_or_default();
        return Err(CallError::Rejected(text));
    }
    if !status.is_success() {
        return Err(CallError::Unavailable(anyhow::anyhow!(
            "valhalla: {status}"
        )));
    }
    resp.json()
        .await
        .map_err(|e| CallError::Unavailable(e.into()))
}

/// Recale une suite. Si Valhalla la refuse en bloc, on la coupe en deux pour
/// isoler la position fautive ; un morceau seul refusé reste droit.
pub async fn match_run(
    client: &reqwest::Client,
    url: &str,
    run: Run,
) -> anyhow::Result<Vec<LegResult>> {
    let mut todo = vec![run];
    let mut out = Vec::new();
    while let Some(run) = todo.pop() {
        match call(client, url, &run).await {
            Ok(resp) => out.extend(legs_of(&run, &resp)),
            Err(CallError::Rejected(why)) if run.points.len() > 2 => {
                tracing::debug!(%why, "valhalla rejected a run, splitting it");
                let mid = run.points.len() / 2;
                todo.push(Run {
                    costing: run.costing,
                    points: run.points[mid..].to_vec(),
                });
                todo.push(Run {
                    costing: run.costing,
                    points: run.points[..=mid].to_vec(),
                });
            }
            Err(CallError::Rejected(_)) => {
                out.push((leg_key(&run.points[0], &run.points[1]), None));
            }
            Err(CallError::Unavailable(e)) => return Err(e),
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Tâche de fond

/// État partagé du recalage.
pub struct Matcher {
    pub url: Option<String>,
    pub paths: RwLock<Paths>,
    pending: Mutex<Vec<(RawPoint, RawPoint)>>,
    notify: Notify,
}

impl Matcher {
    pub fn new(url: Option<String>) -> Self {
        let url = url.filter(|u| !u.trim().is_empty());
        Matcher {
            paths: RwLock::new(Paths {
                enabled: url.is_some(),
                legs: HashMap::new(),
            }),
            url,
            pending: Mutex::new(Vec::new()),
            notify: Notify::new(),
        }
    }

    /// Charge les résultats déjà calculés.
    pub async fn load(&self, db: &SqlitePool) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM matched_legs WHERE version != ?")
            .bind(MATCH_VERSION)
            .execute(db)
            .await?;
        let rows: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT key, path FROM matched_legs")
                .fetch_all(db)
                .await?;
        let mut paths = self.paths.write().unwrap();
        for (key, path) in rows {
            let path = path.as_deref().and_then(decode_polyline);
            paths.insert(key, path.filter(|p| p.len() >= 2));
        }
        Ok(())
    }

    /// Demande le recalage de ces morceaux (en arrière-plan).
    pub fn request(&self, legs: Vec<(RawPoint, RawPoint)>) {
        if self.url.is_none() || legs.is_empty() {
            return;
        }
        *self.pending.lock().unwrap() = legs;
        self.notify.notify_one();
    }

    fn take_pending(&self) -> Vec<(RawPoint, RawPoint)> {
        let legs = std::mem::take(&mut *self.pending.lock().unwrap());
        let paths = self.paths.read().unwrap();
        let mut seen = HashSet::new();
        legs.into_iter()
            .filter(|(a, b)| {
                let key = leg_key(a, b);
                !paths.contains(&key) && seen.insert(key)
            })
            .collect()
    }

    async fn store(&self, db: &SqlitePool, results: Vec<LegResult>) -> anyhow::Result<()> {
        if results.is_empty() {
            return Ok(());
        }
        let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
        for (key, path) in &results {
            sqlx::query(
                "INSERT OR REPLACE INTO matched_legs (key, path, version, created_at)
                 VALUES (?, ?, ?, ?)",
            )
            .bind(key)
            .bind(path.as_deref().map(encode_polyline))
            .bind(MATCH_VERSION)
            .bind(now_ms())
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        let mut paths = self.paths.write().unwrap();
        for (key, path) in results {
            paths.insert(key, path);
        }
        Ok(())
    }

    fn requeue_runs(&self, runs: &[Run]) {
        let mut remaining: Vec<(RawPoint, RawPoint)> = runs
            .iter()
            .flat_map(|r| r.points.windows(2).map(|w| (w[0], w[1])))
            .collect();
        if remaining.is_empty() {
            return;
        }
        let mut pending = self.pending.lock().unwrap();
        remaining.append(&mut pending);
        *pending = remaining;
    }

    /// Recale les morceaux en attente ; rend le nombre de morceaux traités.
    pub async fn process(
        &self,
        db: &SqlitePool,
        client: &reqwest::Client,
    ) -> anyhow::Result<usize> {
        let (done, err) = self.process_inner(db, client).await;
        match err {
            Some(e) => Err(e),
            None => Ok(done),
        }
    }

    async fn process_inner(
        &self,
        db: &SqlitePool,
        client: &reqwest::Client,
    ) -> (usize, Option<anyhow::Error>) {
        let Some(url) = self.url.as_deref() else {
            return (0, None);
        };
        let legs = self.take_pending();
        let (runs, straight) = plan(&legs);
        let mut done = straight.len();
        if let Err(err) = self
            .store(db, straight.into_iter().map(|k| (k, None)).collect())
            .await
        {
            self.requeue_runs(&runs);
            return (0, Some(err));
        }
        for (idx, run) in runs.iter().enumerate() {
            match match_run(client, url, run.clone()).await {
                Ok(results) => {
                    if let Err(err) = self.store(db, results).await {
                        self.requeue_runs(&runs[idx..]);
                        return (done, Some(err));
                    }
                    done += run.points.len().saturating_sub(1);
                }
                Err(err) => {
                    // Remet en file les tronçons restants pour le prochain essai.
                    self.requeue_runs(&runs[idx..]);
                    return (done, Some(err));
                }
            }
        }
        (done, None)
    }
}

/// Lance la tâche de fond, si Valhalla est configuré. `on_update` est appelé
/// quand de nouveaux chemins sont prêts (pour vider le cache du tracé).
pub fn spawn(
    matcher: std::sync::Arc<Matcher>,
    db: SqlitePool,
    on_update: impl Fn() + Send + 'static,
) {
    if matcher.url.is_none() {
        return;
    }
    tokio::spawn(async move {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .expect("http client");
        loop {
            tokio::select! {
                _ = matcher.notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(600)) => {}
            }
            let (done, err) = matcher.process_inner(&db, &client).await;
            if done > 0 {
                tracing::info!(legs = done, "track legs matched to the map");
                on_update();
            }
            if let Some(e) = err {
                tracing::warn!("map matching unavailable: {e:#}");
                tokio::time::sleep(Duration::from_secs(300)).await;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(t_s: i64, lat: f64, lon: f64) -> RawPoint {
        RawPoint {
            recorded_at: 1_800_000_000_000 + t_s * 1000,
            lat,
            lon,
            accuracy: Some(10.0),
            altitude: None,
            speed: None,
            activity: None,
        }
    }

    #[test]
    fn polyline_round_trip() {
        let path = vec![
            (47.141079, 9.521072),
            (47.141681, 9.520396),
            (-33.5, -70.25),
        ];
        let s = encode_polyline(&path);
        assert_eq!(decode_polyline(&s).unwrap(), path);
        // Exemple de la documentation de Google (précision 5), à la précision 6.
        assert_eq!(
            decode_polyline(&encode_polyline(&[(38.5, -120.2), (40.7, -120.95)])).unwrap(),
            vec![(38.5, -120.2), (40.7, -120.95)]
        );
        assert!(decode_polyline("\u{7f}\u{7f}").is_none());
    }

    #[test]
    fn costing_follows_activity_then_speed() {
        let a = pt(0, 47.0, 9.0);
        let walk = pt(60, 47.0007, 9.0); // 78 m en 1 min
        let car = pt(60, 47.006, 9.0); // 667 m en 1 min
        assert_eq!(costing(&a, &walk), Some(Costing::Pedestrian));
        assert_eq!(costing(&a, &car), Some(Costing::Auto));
        let bike = RawPoint {
            activity: Some(Activity::Cycling),
            ..car
        };
        assert_eq!(costing(&a, &bike), Some(Costing::Bicycle));
        // Trop court, trop long, trop rapide (TGV) : ligne droite.
        assert_eq!(costing(&a, &pt(60, 47.0001, 9.0)), None);
        assert_eq!(costing(&a, &pt(3600, 47.1, 9.0)), None);
        assert_eq!(costing(&a, &pt(60, 47.03, 9.0)), None);
    }

    #[test]
    fn plan_groups_consecutive_legs() {
        let p: Vec<_> = (0..6)
            .map(|i| pt(i * 60, 47.0 + i as f64 * 0.0007, 9.0))
            .collect();
        let train = pt(6 * 60, 47.5, 9.0);
        let legs = vec![
            (p[0], p[1]),
            (p[1], p[2]),
            (p[2], p[3]),
            (p[4], p[5]), // pas à la suite
            (p[5], train),
        ];
        let (runs, straight) = plan(&legs);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].points, p[..4].to_vec());
        assert_eq!(runs[1].points, p[4..6].to_vec());
        assert_eq!(straight, vec![leg_key(&p[5], &train)]);
    }

    fn mp(lat: f64, lon: f64, edge: usize, along: f64) -> MatchedPoint {
        MatchedPoint {
            lat,
            lon,
            kind: "matched".into(),
            edge_index: Some(edge),
            distance_along_edge: Some(along),
            distance_from_trace_point: Some(5.0),
        }
    }

    /// Une rue en L : 0 → (0,1) → (0,2) puis vers le nord (1,2).
    fn l_street() -> (Vec<(f64, f64)>, Vec<Edge>) {
        let k = 0.001;
        let shape = vec![(0.0, 0.0), (0.0, k), (0.0, 2.0 * k), (k, 2.0 * k)];
        let edges = vec![
            Edge {
                begin_shape_index: 0,
                end_shape_index: 2,
            },
            Edge {
                begin_shape_index: 2,
                end_shape_index: 3,
            },
        ];
        (shape, edges)
    }

    #[test]
    fn slice_follows_the_street_around_the_corner() {
        let (shape, edges) = l_street();
        let a = mp(0.0, 0.0005, 0, 0.25);
        let b = mp(0.0005, 0.002, 1, 0.5);
        let path = slice(&shape, &edges, &a, &b).unwrap();
        assert_eq!(
            path,
            vec![(0.0, 0.0005), (0.0, 0.001), (0.0, 0.002), (0.0005, 0.002)]
        );
        // Sur la même arête : seulement les sommets entre les deux.
        let c = mp(0.0, 0.0015, 0, 0.75);
        assert_eq!(
            slice(&shape, &edges, &a, &c).unwrap(),
            vec![(0.0, 0.0005), (0.0, 0.001), (0.0, 0.0015)]
        );
        let d = mp(0.0, 0.0008, 0, 0.4);
        assert_eq!(
            slice(&shape, &edges, &a, &d).unwrap(),
            vec![(0.0, 0.0005), (0.0, 0.0008)]
        );
        // En arrière, ou hors chemin : pas de chemin.
        assert!(slice(&shape, &edges, &c, &a).is_none());
        let lost = MatchedPoint {
            kind: "unmatched".into(),
            edge_index: None,
            ..mp(0.0, 0.0, 0, 0.0)
        };
        assert!(slice(&shape, &edges, &a, &lost).is_none());
    }

    #[test]
    fn absurd_detours_stay_straight() {
        let (shape, edges) = l_street();
        // Au coin de la rue : 100 m à vol d'oiseau, 145 m par la rue. Gardé.
        let a = mp(0.0, 0.0013, 0, 0.65);
        let b = mp(0.0006, 0.002, 1, 0.6);
        assert_eq!(decide(&shape, &edges, &a, &b).unwrap().len(), 3);

        // Long détour : 3 km de route pour 300 m à vol d'oiseau.
        let k = 0.0027;
        let shape = vec![(0.0, 0.0), (0.0, 10.0 * k), (k, 10.0 * k), (k, 0.0)];
        let edges = vec![Edge {
            begin_shape_index: 0,
            end_shape_index: 3,
        }];
        let a = mp(0.0, 0.0, 0, 0.0);
        let b = mp(k, 0.0, 0, 1.0);
        assert!(slice(&shape, &edges, &a, &b).is_some());
        assert!(decide(&shape, &edges, &a, &b).is_none());
    }

    #[test]
    fn positions_snapped_too_far_stay_straight() {
        let (shape, edges) = l_street();
        let run = Run {
            costing: Costing::Pedestrian,
            points: vec![
                pt(0, 0.0, 0.0005),
                pt(60, 0.0005, 0.002),
                pt(120, 0.001, 0.002),
            ],
        };
        let mut far = mp(0.0005, 0.002, 1, 0.5);
        far.distance_from_trace_point = Some(40.0);
        let resp = |middle: MatchedPoint| TraceResponse {
            shape: encode_polyline(&shape),
            edges: edges.clone(),
            matched_points: vec![mp(0.0, 0.0005, 0, 0.25), middle, mp(0.001, 0.002, 1, 1.0)],
        };
        let near = legs_of(&run, &resp(mp(0.0005, 0.002, 1, 0.5)));
        assert!(near.iter().all(|(_, p)| p.is_some()));
        // Précision de 10 m : 40 m d'écart, c'est une autre rue.
        let far_legs = legs_of(&run, &resp(far));
        assert!(far_legs.iter().all(|(_, p)| p.is_none()));
        // Avec une mauvaise précision annoncée (25 m), 40 m reste crédible.
        let mut vague = run.clone();
        vague.points[1].accuracy = Some(25.0);
        let mut far = mp(0.0005, 0.002, 1, 0.5);
        far.distance_from_trace_point = Some(40.0);
        assert!(legs_of(&vague, &resp(far)).iter().all(|(_, p)| p.is_some()));
    }

    #[test]
    fn paths_lookup() {
        let a = pt(0, 47.0, 9.0);
        let b = pt(60, 47.001, 9.0);
        let mut paths = Paths {
            enabled: true,
            ..Paths::default()
        };
        assert_eq!(paths.leg(&a, &b), Leg::Unknown);
        let path = vec![(47.0, 9.0), (47.0005, 9.0005), (47.001, 9.0)];
        paths.insert(leg_key(&a, &b), Some(path.clone()));
        assert_eq!(paths.leg(&a, &b), Leg::Path(&path));
        assert!(paths.length_m(&[a, b]) > haversine_m(47.0, 9.0, 47.001, 9.0));
        paths.insert(leg_key(&b, &a), None);
        assert_eq!(paths.leg(&b, &a), Leg::Straight);
        // Sans Valhalla, tout est droit.
        assert_eq!(Paths::default().leg(&a, &b), Leg::Straight);
    }
}
