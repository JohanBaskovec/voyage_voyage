//! Transformation des positions brutes en un tracé public propre :
//! filtrage des points aberrants, zones floues, découpage par jour,
//! simplification (Ramer–Douglas–Peucker).

use chrono::{NaiveDate, TimeZone};

use crate::matching::{Leg, Paths};
use chrono_tz::Tz;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawPoint {
    pub recorded_at: i64, // ms UTC
    pub lat: f64,
    pub lon: f64,
    pub accuracy: Option<f64>,
    pub altitude: Option<f64>,
    /// Vitesse mesurée par le GPS (effet Doppler), en m/s.
    pub speed: Option<f64>,
    /// Activité détectée par les capteurs du téléphone.
    pub activity: Option<Activity>,
}

/// Ce que fait le téléphone d'après ses capteurs (accéléromètre…), envoyé
/// par l'appli avec chaque position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Still,
    Walking,
    Running,
    Cycling,
    Vehicle,
}

impl Activity {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "still" => Self::Still,
            "walking" => Self::Walking,
            "running" => Self::Running,
            "cycling" => Self::Cycling,
            "vehicle" => Self::Vehicle,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Still => "still",
            Self::Walking => "walking",
            Self::Running => "running",
            Self::Cycling => "cycling",
            Self::Vehicle => "vehicle",
        }
    }
}

impl RawPoint {
    /// Le téléphone dit qu'il ne bouge pas (capteurs ou vitesse GPS nulle).
    fn says_still(&self) -> bool {
        self.activity == Some(Activity::Still) || self.speed.is_some_and(|s| s < STILL_SPEED_MPS)
    }

    /// Le téléphone dit qu'il se déplace vraiment. La marche n'en fait pas
    /// partie : on marche aussi dans un appartement.
    fn says_moving(&self) -> bool {
        matches!(
            self.activity,
            Some(Activity::Running | Activity::Cycling | Activity::Vehicle)
        ) || self.speed.is_some_and(|s| s >= MOVING_SPEED_MPS)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zone {
    pub lat: f64,
    pub lon: f64,
    pub radius_m: f64,
}

impl Zone {
    pub fn contains(&self, lat: f64, lon: f64) -> bool {
        haversine_m(self.lat, self.lon, lat, lon) <= self.radius_m
    }
}

/// Précision au-delà de laquelle un point est ignoré (mètres).
pub const MAX_ACCURACY_M: f64 = 100.0;
/// Vitesse au-delà de laquelle un saut est considéré comme une erreur GPS
/// (m/s, ≈ 350 km/h : un TGV passe, un saut de 50 km en une minute non).
const MAX_SPEED_MPS: f64 = 97.0;
/// Distance minimale entre deux points gardés : évite les « étoiles »
/// dessinées par le bruit GPS quand on ne bouge pas (mètres).
const MIN_STEP_M: f64 = 25.0;
/// Quand le téléphone se dit immobile, un saut plus court que ça est du
/// bruit (mètres). Un vrai déplacement finit toujours par le dépasser, même
/// si les capteurs se trompent (téléphone posé sur la tablette d'un train).
const STILL_JUMP_M: f64 = 300.0;
/// En dessous, la vitesse GPS dit « immobile » ; au-dessus de la seconde,
/// « en mouvement » (m/s).
const STILL_SPEED_MPS: f64 = 0.3;
const MOVING_SPEED_MPS: f64 = 1.0;
/// Un aller-retour éclair A → B → A (en moins de 5 minutes, avec B au moins
/// deux fois plus loin que le retour) est un pic de bruit.
const SPIKE_MAX_MS: i64 = 5 * 60_000;
const SPIKE_MIN_M: f64 = 50.0;
/// … 20 minutes si A ou C est un arrêt, sans limite si les deux le sont.
const SPIKE_NEAR_STAY_MAX_MS: i64 = 20 * 60_000;
/// Au début ou à la fin des données, un point à moins de 1 km d'un arrêt,
/// sans signe de mouvement, est traité comme un pic.
const EDGE_SPIKE_MAX_M: f64 = 1000.0;
/// Rester au moins 10 minutes dans un rayon de 250 m, c'est un arrêt : tous
/// les points (le bruit du Wi-Fi à l'intérieur dessine des zigzags de
/// plusieurs centaines de mètres) sont remplacés par leur position médiane.
const STAY_RADIUS_M: f64 = 250.0;
const STAY_MIN_MS: i64 = 10 * 60_000;
const STAY_MIN_POINTS: usize = 3;
/// Voir `looks_like_noise`.
const NOISE_MIN_STEP_RATIO: f64 = 0.6;
/// Pendant un arrêt, on tolère trois points aberrants d'affilée, s'ils sont
/// suivis d'un retour en moins d'une heure (un vrai aller-retour d'une heure
/// laisse bien plus de points).
const STAY_MAX_OUTLIERS: usize = 3;
const STAY_OUTLIER_MAX_MS: i64 = 60 * 60_000;
/// Tolérance de simplification du tracé (mètres) : assez fine pour que le
/// tracé suive les rues de près.
const SIMPLIFY_TOLERANCE_M: f64 = 5.0;

const EARTH_RADIUS_M: f64 = 6_371_008.8;

pub fn haversine_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = (lat2 - lat1).to_radians();
    let dl = (lon2 - lon1).to_radians();
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * a.sqrt().asin()
}

/// Supprime les points imprécis, les sauts impossibles et le bruit à l'arrêt.
/// Les points doivent être triés par date.
pub fn clean(points: &[RawPoint]) -> Vec<RawPoint> {
    let once = collapse_stays(&remove_spikes(filter(points)));
    // Seconde passe : les pics restés entre deux arrêts au même endroit
    // disparaissent, et ces arrêts fusionnent.
    collapse_stays(&remove_spikes(once))
}

/// Premier tri, point par point, par rapport au dernier point gardé.
fn filter(points: &[RawPoint]) -> Vec<RawPoint> {
    let mut kept: Vec<RawPoint> = Vec::with_capacity(points.len());
    for p in points {
        if !p.lat.is_finite() || !p.lon.is_finite() {
            continue;
        }
        if p.accuracy.is_some_and(|a| a > MAX_ACCURACY_M) {
            continue;
        }
        // Cohérence avec la vitesse GPS : si ce point a une vitesse mesurée
        // et que le saut depuis le précédent est bien plus grand qu'elle ne
        // le permet, c'est le précédent (sans signe de mouvement) qui était faux.
        if let Some(last) = kept.last()
            && !last.says_moving()
            && incoherent_jump(last, p)
        {
            kept.pop();
        }
        if let Some(last) = kept.last() {
            let d = haversine_m(last.lat, last.lon, p.lat, p.lon);
            let min_step = MIN_STEP_M.max(p.accuracy.unwrap_or(0.0));
            if d < min_step {
                continue;
            }
            if p.says_still() && d < STILL_JUMP_M {
                continue;
            }
            let dt = (p.recorded_at - last.recorded_at) as f64 / 1000.0;
            if d > 1000.0 && d / dt.max(1.0) > MAX_SPEED_MPS {
                continue;
            }
        }
        kept.push(*p);
    }
    kept
}

fn incoherent_jump(from: &RawPoint, to: &RawPoint) -> bool {
    let Some(speed) = to.speed else {
        return false;
    };
    let dt = (to.recorded_at - from.recorded_at) as f64 / 1000.0;
    let d = haversine_m(from.lat, from.lon, to.lat, to.lon);
    let margin = from.accuracy.unwrap_or(0.0) + to.accuracy.unwrap_or(0.0);
    d > SPIKE_MIN_M * 2.0 && d > (3.0 * speed + 2.0) * dt.max(0.0) + margin
}

/// Retire les pics A → B → C où B part loin puis revient aussitôt près de A,
/// sauf si le téléphone dit qu'il bougeait vraiment en B (lacets de montagne).
/// Si le téléphone était immobile en A ou en C, B peut être plus lent.
fn remove_spikes(points: Vec<RawPoint>) -> Vec<RawPoint> {
    let mut out: Vec<RawPoint> = Vec::with_capacity(points.len());
    for c in points {
        if let [.., a, b] = out[..] {
            let ab = haversine_m(a.lat, a.lon, b.lat, b.lon);
            let bc = haversine_m(b.lat, b.lon, c.lat, c.lon);
            let ac = haversine_m(a.lat, a.lon, c.lat, c.lon);
            let out_and_back = ab.min(bc);
            // Près d'un arrêt, le pic peut être plus lent.
            let window = match (a.says_still(), c.says_still()) {
                (true, true) => i64::MAX,
                (true, false) | (false, true) => SPIKE_NEAR_STAY_MAX_MS,
                (false, false) => SPIKE_MAX_MS,
            };
            if c.recorded_at - a.recorded_at <= window
                && out_and_back > SPIKE_MIN_M
                && out_and_back > 2.0 * ac
                && !b.says_moving()
            {
                out.pop();
            }
        }
        out.push(c);
    }
    // Aux deux bouts, un point isolé à côté d'un arrêt est aussi du bruit
    // (sinon la dernière position publique pourrait tomber dessus).
    if let [a, b, ..] = out[..]
        && is_edge_spike(&b, &a)
    {
        out.remove(0);
    }
    if let [.., a, b] = out[..]
        && is_edge_spike(&a, &b)
    {
        out.pop();
    }
    out
}

fn is_edge_spike(still: &RawPoint, p: &RawPoint) -> bool {
    let d = haversine_m(still.lat, still.lon, p.lat, p.lon);
    still.says_still() && !p.says_moving() && d > SPIKE_MIN_M && d < EDGE_SPIKE_MAX_M
}

/// Remplace chaque arrêt (au moins `STAY_MIN_MS` dans `STAY_RADIUS_M`) par
/// deux points à sa position médiane : l'arrivée et le départ.
fn collapse_stays(points: &[RawPoint]) -> Vec<RawPoint> {
    let mut out = Vec::with_capacity(points.len());
    let mut i = 0;
    while i < points.len() {
        let members = grow_stay(points, i);
        let (first, last) = (points[i], points[*members.last().unwrap()]);
        let center = median(points, &members);
        if members.len() < STAY_MIN_POINTS
            || last.recorded_at - first.recorded_at < STAY_MIN_MS
            || !looks_like_noise(points, &members, &center)
        {
            out.push(first);
            i += 1;
            continue;
        }
        out.push(RawPoint {
            recorded_at: first.recorded_at,
            ..center
        });
        out.push(RawPoint {
            recorded_at: last.recorded_at,
            ..center
        });
        i = members.last().unwrap() + 1;
    }
    out
}

/// Indices des points qui restent près du centre (médiane, insensible aux
/// points aberrants) de ceux qui commencent en `start`. Quelques points
/// aberrants suivis d'un retour sont ignorés.
fn grow_stay(points: &[RawPoint], start: usize) -> Vec<usize> {
    let mut members = vec![start];
    if points[start].says_moving() {
        return members;
    }
    let (mut lats, mut lons) = (vec![points[start].lat], vec![points[start].lon]);
    let mut j = start + 1;
    while j < points.len() {
        let (lat, lon) = (lats[lats.len() / 2], lons[lons.len() / 2]);
        // Un point en mouvement (vitesse GPS…) termine l'arrêt, même s'il est
        // encore proche : sinon une promenade lente serait prise pour du bruit.
        let near =
            |p: &RawPoint| !p.says_moving() && haversine_m(lat, lon, p.lat, p.lon) <= STAY_RADIUS_M;
        let before = points[j - 1].recorded_at;
        let Some(k) = (j..points.len().min(j + 1 + STAY_MAX_OUTLIERS)).find(|&k| {
            near(&points[k]) && (k == j || points[k].recorded_at - before <= STAY_OUTLIER_MAX_MS)
        }) else {
            break;
        };
        members.push(k);
        insert_sorted(&mut lats, points[k].lat);
        insert_sorted(&mut lons, points[k].lon);
        j = k + 1;
    }
    members
}

/// Le bruit saute d'un bout à l'autre de l'arrêt ; une promenade lente
/// (sans vitesse GPS) avance à petits pas réguliers et reste un trajet. On
/// compare la longueur moyenne d'un pas à la distance moyenne au centre :
/// environ 1,4 pour des points tirés au hasard dans un disque, bien moins
/// pour une marche. Tous les points doivent aussi rester près du centre
/// final (le centre a pu suivre la marche).
fn looks_like_noise(points: &[RawPoint], members: &[usize], center: &RawPoint) -> bool {
    let to_center = |k: usize| haversine_m(center.lat, center.lon, points[k].lat, points[k].lon);
    if members.iter().any(|&k| to_center(k) > STAY_RADIUS_M) {
        return false;
    }
    let spread = members.iter().map(|&k| to_center(k)).sum::<f64>() / members.len() as f64;
    if spread < SPIKE_MIN_M {
        return true;
    }
    let steps = members
        .windows(2)
        .map(|w| {
            let (a, b) = (&points[w[0]], &points[w[1]]);
            haversine_m(a.lat, a.lon, b.lat, b.lon)
        })
        .sum::<f64>()
        / (members.len() - 1) as f64;
    steps >= NOISE_MIN_STEP_RATIO * spread
}

fn insert_sorted(v: &mut Vec<f64>, x: f64) {
    let at = v.partition_point(|&y| y < x);
    v.insert(at, x);
}

fn median(points: &[RawPoint], members: &[usize]) -> RawPoint {
    fn mid(mut v: Vec<f64>) -> Option<f64> {
        if v.is_empty() {
            return None;
        }
        v.sort_by(f64::total_cmp);
        Some(v[v.len() / 2])
    }
    let values = |f: fn(&RawPoint) -> Option<f64>| -> Vec<f64> {
        members.iter().filter_map(|&i| f(&points[i])).collect()
    };
    let first = points[members[0]];
    RawPoint {
        lat: mid(values(|p| Some(p.lat))).unwrap_or(first.lat),
        lon: mid(values(|p| Some(p.lon))).unwrap_or(first.lon),
        accuracy: mid(values(|p| p.accuracy)),
        altitude: mid(values(|p| p.altitude)),
        speed: None,
        activity: Some(Activity::Still),
        ..first
    }
}

/// Longueur totale d'une suite de points, en mètres.
pub fn length_m(points: &[RawPoint]) -> f64 {
    points
        .windows(2)
        .map(|w| haversine_m(w[0].lat, w[0].lon, w[1].lat, w[1].lon))
        .sum()
}

/// Ramer–Douglas–Peucker sur une projection locale en mètres.
pub fn simplify(points: &[RawPoint], tolerance_m: f64) -> Vec<RawPoint> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let lat0 = points[0].lat.to_radians();
    let k = EARTH_RADIUS_M * std::f64::consts::PI / 180.0;
    let xy: Vec<(f64, f64)> = points
        .iter()
        .map(|p| (p.lon * k * lat0.cos(), p.lat * k))
        .collect();

    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0usize, points.len() - 1)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let (mut max_d, mut max_i) = (0.0, start);
        for i in start + 1..end {
            let d = point_segment_distance(xy[i], xy[start], xy[end]);
            if d > max_d {
                max_d = d;
                max_i = i;
            }
        }
        if max_d > tolerance_m {
            keep[max_i] = true;
            stack.push((start, max_i));
            stack.push((max_i, end));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

fn point_segment_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    let (px, py) = (a.0 + t * dx, a.1 + t * dy);
    ((p.0 - px).powi(2) + (p.1 - py).powi(2)).sqrt()
}

/// Une journée du tracé : plusieurs segments si une zone floue l'a coupée.
#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    pub date: NaiveDate,
    pub segments: Vec<Vec<RawPoint>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublicTrack {
    pub days: Vec<Day>,
    pub last: Option<RawPoint>,
    pub distance_m: f64,
    pub first_date: Option<NaiveDate>,
    pub last_date: Option<NaiveDate>,
    /// Morceaux visibles pas encore recalés sur les chemins.
    pub pending: Vec<(RawPoint, RawPoint)>,
}

impl PublicTrack {
    /// Nombre de jours de voyage (du premier au dernier jour publié).
    pub fn day_count(&self) -> i64 {
        match (self.first_date, self.last_date) {
            (Some(a), Some(b)) => (b - a).num_days() + 1,
            _ => 0,
        }
    }
}

/// Construit le tracé public à partir de points déjà filtrés par date. Les
/// morceaux déjà recalés suivent les chemins (`paths`).
pub fn build(points: &[RawPoint], zones: &[Zone], tz: Tz, paths: &Paths) -> PublicTrack {
    let cleaned = clean(points);
    build_cleaned(&cleaned, zones, tz, paths)
}

/// Variante de [`build`] sur des points déjà nettoyés par [`clean`].
pub fn build_cleaned(cleaned: &[RawPoint], zones: &[Zone], tz: Tz, paths: &Paths) -> PublicTrack {
    let distance_m = paths.length_m(cleaned);
    let local_date = |p: &RawPoint| {
        tz.timestamp_millis_opt(p.recorded_at)
            .single()
            .map(|dt| dt.date_naive())
            .unwrap_or_default()
    };

    let mut days: Vec<Day> = Vec::new();
    let mut last_visible: Option<RawPoint> = None;
    // Vrai si le point précédent était visible (hors zone floue).
    let mut connected = false;

    for p in cleaned {
        if zones.iter().any(|z| z.contains(p.lat, p.lon)) {
            connected = false;
            continue;
        }
        let date = local_date(p);
        let new_day = days.last().is_none_or(|d| d.date != date);
        if new_day {
            days.push(Day {
                date,
                segments: Vec::new(),
            });
        }
        let day = days.last_mut().unwrap();
        if !connected || day.segments.is_empty() {
            let mut segment = Vec::new();
            // Relie la journée à la précédente pour que la ligne soit continue.
            if connected && new_day {
                segment.extend(last_visible);
            }
            day.segments.push(segment);
        }
        day.segments.last_mut().unwrap().push(*p);
        last_visible = Some(*p);
        connected = true;
    }

    let mut pending = Vec::new();
    for day in &mut days {
        for segment in &mut day.segments {
            let followed = follow_paths(segment, paths, zones, &mut pending);
            *segment = simplify(&followed, SIMPLIFY_TOLERANCE_M);
        }
    }

    PublicTrack {
        first_date: cleaned.first().map(local_date),
        last_date: cleaned.last().map(local_date),
        days,
        last: last_visible,
        distance_m,
        pending,
    }
}

/// Remplace chaque morceau d'une portion visible par son chemin, s'il est
/// connu et ne traverse pas de zone floue. Une position entre deux chemins
/// laisse place à sa version recalée (sinon, de petits pics vers le GPS).
/// Les morceaux pas encore recalés sont ajoutés à `pending`.
fn follow_paths(
    segment: &[RawPoint],
    paths: &Paths,
    zones: &[Zone],
    pending: &mut Vec<(RawPoint, RawPoint)>,
) -> Vec<RawPoint> {
    let legs: Vec<Option<&[(f64, f64)]>> = segment
        .windows(2)
        .map(|w| match paths.leg(&w[0], &w[1]) {
            Leg::Unknown => {
                pending.push((w[0], w[1]));
                None
            }
            Leg::Straight => None,
            Leg::Path(path) => {
                let hidden = path
                    .iter()
                    .any(|&(lat, lon)| zones.iter().any(|z| z.contains(lat, lon)));
                (!hidden).then_some(path)
            }
        })
        .collect();
    let mut out: Vec<RawPoint> = Vec::with_capacity(segment.len());
    for (i, p) in segment.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|j| legs[j]);
        let after = legs.get(i).copied().flatten();
        if before.is_none() && after.is_none() {
            out.push(*p);
        }
        for &(lat, lon) in after.unwrap_or_default() {
            out.push(RawPoint {
                recorded_at: p.recorded_at,
                lat,
                lon,
                accuracy: None,
                altitude: None,
                speed: None,
                activity: None,
            });
        }
    }
    out.dedup_by(|a, b| a.lat == b.lat && a.lon == b.lon);
    out
}

/// Export GeoJSON : une entité MultiLineString par jour (propriété `t`
/// entre 0 et 1 pour colorer le trajet dans le temps) + la dernière
/// position publique. Les statistiques sont dans le membre `stats`.
pub fn to_geojson(track: &PublicTrack) -> Value {
    let n = track.days.len();
    let mut features: Vec<Value> = track
        .days
        .iter()
        .enumerate()
        .map(|(i, day)| {
            let t = if n > 1 {
                i as f64 / (n - 1) as f64
            } else {
                1.0
            };
            let lines: Vec<Vec<[f64; 2]>> = day
                .segments
                .iter()
                .filter(|s| s.len() >= 2)
                .map(|s| s.iter().map(|p| [round6(p.lon), round6(p.lat)]).collect())
                .collect();
            json!({
                "type": "Feature",
                "properties": { "kind": "day", "date": day.date.to_string(), "t": t },
                "geometry": { "type": "MultiLineString", "coordinates": lines },
            })
        })
        .collect();

    if let Some(last) = track.last {
        features.push(json!({
            "type": "Feature",
            "properties": { "kind": "last", "recorded_at": last.recorded_at },
            "geometry": { "type": "Point", "coordinates": [round6(last.lon), round6(last.lat)] },
        }));
    }

    json!({
        "type": "FeatureCollection",
        "features": features,
        "stats": {
            "distance_km": (track.distance_m / 100.0).round() / 10.0,
            "days": track.day_count(),
            "first_date": track.first_date.map(|d| d.to_string()),
            "last_date": track.last_date.map(|d| d.to_string()),
        },
    })
}

fn round6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3_600_000;

    fn p(t_h: f64, lat: f64, lon: f64) -> RawPoint {
        RawPoint {
            recorded_at: 1_780_300_800_000 + (t_h * H as f64) as i64,
            lat,
            lon,
            accuracy: Some(10.0),
            altitude: None,
            speed: None,
            activity: None,
        }
    }

    #[test]
    fn haversine_paris_lyon() {
        let d = haversine_m(48.8566, 2.3522, 45.7640, 4.8357);
        assert!((d - 392_000.0).abs() < 2_000.0, "{d}");
    }

    #[test]
    fn clean_drops_inaccurate_jitter_and_jumps() {
        let mut bad = p(0.1, 48.0, 2.0);
        bad.accuracy = Some(500.0);
        let pts = vec![
            p(0.0, 48.0, 2.0),
            bad,
            p(0.2, 48.00005, 2.0), // ~5 m : bruit à l'arrêt
            p(0.25, 49.0, 2.0),    // 111 km en 3 min : saut GPS
            p(1.0, 48.01, 2.0),    // 1,1 km en 1 h : ok
        ];
        let out = clean(&pts);
        assert_eq!(out, vec![pts[0], pts[4]]);
    }

    /// Petit générateur pseudo-aléatoire reproductible.
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    const HOME: (f64, f64) = (43.2951, -0.3708);
    /// Mètres → degrés de latitude (et de longitude à cette latitude).
    const M_LAT: f64 = 1.0 / 111_195.0;
    const M_LON: f64 = 1.0 / 80_950.0;

    /// Le téléphone posé dans l'appartement : le Wi-Fi place les points
    /// jusqu'à 180 m autour, avec parfois un pic à 450 m. L'appli n'enregistre
    /// que les sauts de plus de 100 m (toutes les 30 s au plus) et un point
    /// toutes les 15 minutes sinon.
    fn indoor(out: &mut Vec<RawPoint>, rng: &mut Lcg, from_h: f64, hours: f64) {
        let mut t = from_h;
        let mut last = HOME;
        while t < from_h + hours {
            t += (30.0 + rng.next() * 600.0) / 3600.0;
            let spike = rng.next() < 0.05;
            let r = if spike { 450.0 } else { rng.next() * 180.0 };
            let a = rng.next() * std::f64::consts::TAU;
            let pos = (HOME.0 + r * a.sin() * M_LAT, HOME.1 + r * a.cos() * M_LON);
            let jump = haversine_m(last.0, last.1, pos.0, pos.1);
            if jump < 100.0 && rng.next() < 0.8 {
                continue;
            }
            let mut q = p(t, pos.0, pos.1);
            q.accuracy = Some(20.0 + rng.next() * 60.0);
            out.push(q);
            last = pos;
        }
    }

    #[test]
    fn indoor_jitter_collapses_to_one_place() {
        let mut rng = Lcg(42);
        let mut pts = Vec::new();
        indoor(&mut pts, &mut rng, 0.0, 30.0);
        assert!(pts.len() > 50, "{}", pts.len());
        assert!(
            length_m(&filter(&pts)) > 5_000.0,
            "le bruit doit être visible avant"
        );

        let out = clean(&pts);
        assert!(length_m(&out) < 100.0, "{} m", length_m(&out));
        let last = out.last().unwrap();
        assert!(haversine_m(HOME.0, HOME.1, last.lat, last.lon) < 60.0);
        assert_eq!(out.len(), 2);
        // L'arrivée et le départ de l'arrêt gardent leurs heures (à un pic
        // près au début).
        assert!(out[0].recorded_at - pts[0].recorded_at < 15 * 60_000);
        assert_eq!(last.recorded_at, pts.last().unwrap().recorded_at);
    }

    #[test]
    fn a_real_walk_from_home_is_kept() {
        // Avec la vitesse GPS (toujours là dehors), la marche est toujours
        // gardée ; il reste parfois un pic de bruit à côté. Sans vitesse,
        // la marche est presque toujours gardée.
        let runs = |speed| (1..200).map(move |seed| walk_from_home(seed, speed));
        assert!(runs(Some(1.4)).all(|(len, north)| len > 1_000.0 && north > 500.0));
        let clean_runs = runs(Some(1.4)).filter(|&(len, _)| len < 1_750.0).count();
        assert!(clean_runs >= 185, "{clean_runs}");
        let kept = runs(None)
            .filter(|&(len, north)| (1_000.0..2_300.0).contains(&len) && north > 500.0)
            .count();
        assert!(kept >= 180, "{kept}");
    }

    #[test]
    fn indoor_jitter_many_seeds() {
        let mut lengths: Vec<f64> = (1..200)
            .map(|seed| {
                let mut rng = Lcg(seed);
                let mut pts = Vec::new();
                indoor(&mut pts, &mut rng, 0.0, 30.0);
                length_m(&clean(&pts))
            })
            .collect();
        lengths.sort_by(f64::total_cmp);
        // 30 h de bruit : environ 47 km dessinés avant ce filtre.
        assert!(lengths[190] < 150.0, "{lengths:?}");
        assert!(lengths[198] < 2_000.0, "{lengths:?}");
    }

    /// Longueur du tracé nettoyé et point le plus au nord (mètres).
    fn walk_from_home(seed: u64, speed: Option<f64>) -> (f64, f64) {
        let mut rng = Lcg(seed);
        let mut pts = Vec::new();
        indoor(&mut pts, &mut rng, 0.0, 2.0);
        // Aller-retour à pied jusqu'à 600 m au nord : 1,4 m/s, un point toutes
        // les 30 s (42 m).
        let start = pts.last().unwrap().recorded_at;
        for k in 1..=28 {
            let d = if k <= 14 { k } else { 28 - k } as f64 * 42.0;
            let mut q = p(0.0, HOME.0 + d * M_LAT, HOME.1);
            q.recorded_at = start + k * 30_000;
            q.speed = speed;
            pts.push(q);
        }
        indoor(&mut pts, &mut rng, 2.3, 2.0);

        let out = clean(&pts);
        let north = out.iter().map(|q| q.lat).fold(f64::MIN, f64::max);
        (length_m(&out), (north - HOME.0) / M_LAT)
    }

    #[test]
    fn still_phone_ignores_small_jumps_but_not_a_train() {
        let mut pts = vec![p(0.0, 48.0, 2.0)];
        for (k, dlat) in [(1, 0.0015), (2, -0.001), (3, 0.002)] {
            let mut q = p(k as f64 * 0.1, 48.0 + dlat, 2.0);
            q.activity = Some(Activity::Still);
            pts.push(q);
        }
        // Le téléphone posé sur la tablette d'un train se croit immobile,
        // mais avance de plusieurs kilomètres : on garde.
        for k in 1..=3 {
            let mut q = p(0.3 + k as f64 * 0.05, 48.0 + k as f64 * 0.03, 2.0);
            q.activity = Some(Activity::Still);
            pts.push(q);
        }
        let out = clean(&pts);
        assert_eq!(out, [&pts[..1], &pts[4..]].concat());
    }

    #[test]
    fn spikes_are_removed_unless_really_moving() {
        let a = p(0.0, 48.0, 2.0);
        let b = p(0.02, 48.004, 2.0); // 445 m, 72 s plus tard
        let c = p(0.04, 48.0003, 2.0); // revient à 33 m de A
        let d = p(1.0, 48.05, 2.0);
        assert_eq!(clean(&[a, b, c, d]), vec![a, c, d]);

        // Lacet de montagne : la voiture roule vraiment (vitesse GPS).
        let b = RawPoint {
            speed: Some(12.0),
            ..b
        };
        assert_eq!(clean(&[a, b, c, d]), vec![a, b, c, d]);
    }

    #[test]
    fn a_point_contradicting_the_next_gps_speed_is_dropped() {
        let a = p(0.0, 48.0, 2.0);
        let b = p(0.5, 48.004, 2.0); // 445 m plus loin, sans vitesse
        let mut c = p(0.51, 48.0006, 2.0); // 36 s après, revenu près de A…
        c.speed = Some(1.2); // … à pied : B était faux.
        assert_eq!(clean(&[a, b, c]), vec![a, c]);

        // Une voiture qui s'arrête : rien n'est retiré.
        let b = RawPoint {
            speed: Some(14.0),
            ..b
        };
        c.speed = Some(0.0);
        assert_eq!(clean(&[a, b, c]), vec![a, b, c]);
    }

    #[test]
    fn activity_names() {
        for a in [
            Activity::Still,
            Activity::Walking,
            Activity::Running,
            Activity::Cycling,
            Activity::Vehicle,
        ] {
            assert_eq!(Activity::parse(a.as_str()), Some(a));
        }
        assert_eq!(Activity::parse("teleporting"), None);
    }

    #[test]
    fn simplify_removes_collinear_points() {
        let pts: Vec<_> = (0..100)
            .map(|i| p(i as f64, 48.0 + i as f64 * 0.001, 2.0))
            .collect();
        let s = simplify(&pts, 10.0);
        assert_eq!(s, vec![pts[0], pts[99]]);

        let corner = vec![p(0.0, 48.0, 2.0), p(1.0, 48.01, 2.0), p(2.0, 48.01, 2.01)];
        assert_eq!(simplify(&corner, 10.0).len(), 3);
    }

    #[test]
    fn build_splits_days_and_keeps_line_continuous() {
        // 1er juin 2026 à 10h et 12h, puis 2 juin à 10h et 12h (heure de Paris).
        let pts = vec![
            p(0.0, 48.0, 2.0),
            p(2.0, 48.1, 2.0),
            p(24.0, 48.2, 2.0),
            p(26.0, 48.3, 2.0),
        ];
        let track = build(&pts, &[], chrono_tz::Europe::Paris, &Paths::default());
        assert_eq!(track.days.len(), 2);
        // Le 2e jour commence par le dernier point du 1er.
        assert_eq!(track.days[1].segments[0][0], pts[1]);
        assert_eq!(track.last, Some(pts[3]));
        assert_eq!(track.day_count(), 2);
        assert!(
            (track.distance_m - 33_360.0).abs() < 200.0,
            "{}",
            track.distance_m
        );
    }

    #[test]
    fn build_hides_privacy_zones() {
        let pts = vec![
            p(0.0, 48.0, 2.0),
            p(1.0, 48.1, 2.0),
            p(2.0, 48.2, 2.0),
            p(3.0, 48.3, 2.0),
        ];
        let zone = Zone {
            lat: 48.1,
            lon: 2.0,
            radius_m: 500.0,
        };
        let track = build(&pts, &[zone], chrono_tz::Europe::Paris, &Paths::default());
        let day = &track.days[0];
        assert_eq!(day.segments.len(), 2);
        assert!(
            day.segments
                .iter()
                .flatten()
                .all(|q| !zone.contains(q.lat, q.lon))
        );

        // Si la dernière position est dans une zone, on montre la précédente.
        let track = build(
            &pts[..2],
            &[zone],
            chrono_tz::Europe::Paris,
            &Paths::default(),
        );
        assert_eq!(track.last, Some(pts[0]));
    }

    #[test]
    fn geojson_shape() {
        let pts = vec![p(0.0, 48.0, 2.0), p(1.0, 48.1, 2.0)];
        let gj = to_geojson(&build(
            &pts,
            &[],
            chrono_tz::Europe::Paris,
            &Paths::default(),
        ));
        assert_eq!(gj["features"].as_array().unwrap().len(), 2);
        assert_eq!(gj["features"][0]["geometry"]["type"], "MultiLineString");
        assert_eq!(gj["features"][1]["properties"]["kind"], "last");
        assert_eq!(gj["stats"]["days"], 1);
        assert_eq!(gj["stats"]["distance_km"], 11.1);
    }

    #[test]
    fn empty_track() {
        let gj = to_geojson(&build(
            &[],
            &[],
            chrono_tz::Europe::Paris,
            &Paths::default(),
        ));
        assert_eq!(gj["features"].as_array().unwrap().len(), 0);
        assert_eq!(gj["stats"]["days"], 0);
    }
}
