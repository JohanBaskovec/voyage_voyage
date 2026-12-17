//! Transformation des positions brutes en un tracé public propre :
//! filtrage des points aberrants, zones floues, découpage par jour,
//! simplification (Ramer–Douglas–Peucker).

use chrono::{NaiveDate, TimeZone};
use chrono_tz::Tz;
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawPoint {
    pub recorded_at: i64, // ms UTC
    pub lat: f64,
    pub lon: f64,
    pub accuracy: Option<f64>,
    pub altitude: Option<f64>,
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
/// Tolérance de simplification du tracé (mètres).
const SIMPLIFY_TOLERANCE_M: f64 = 10.0;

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
    let mut kept: Vec<RawPoint> = Vec::with_capacity(points.len());
    for p in points {
        if !p.lat.is_finite() || !p.lon.is_finite() {
            continue;
        }
        if p.accuracy.is_some_and(|a| a > MAX_ACCURACY_M) {
            continue;
        }
        if let Some(last) = kept.last() {
            let d = haversine_m(last.lat, last.lon, p.lat, p.lon);
            let min_step = MIN_STEP_M.max(p.accuracy.unwrap_or(0.0));
            if d < min_step {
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

/// Construit le tracé public à partir de points déjà filtrés par date.
pub fn build(points: &[RawPoint], zones: &[Zone], tz: Tz) -> PublicTrack {
    let cleaned = clean(points);
    let distance_m = length_m(&cleaned);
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

    for p in &cleaned {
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

    for day in &mut days {
        for segment in &mut day.segments {
            *segment = simplify(segment, SIMPLIFY_TOLERANCE_M);
        }
    }

    PublicTrack {
        first_date: cleaned.first().map(local_date),
        last_date: cleaned.last().map(local_date),
        days,
        last: last_visible,
        distance_m,
    }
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
        let track = build(&pts, &[], chrono_tz::Europe::Paris);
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
        let track = build(&pts, &[zone], chrono_tz::Europe::Paris);
        let day = &track.days[0];
        assert_eq!(day.segments.len(), 2);
        assert!(
            day.segments
                .iter()
                .flatten()
                .all(|q| !zone.contains(q.lat, q.lon))
        );

        // Si la dernière position est dans une zone, on montre la précédente.
        let track = build(&pts[..2], &[zone], chrono_tz::Europe::Paris);
        assert_eq!(track.last, Some(pts[0]));
    }

    #[test]
    fn geojson_shape() {
        let pts = vec![p(0.0, 48.0, 2.0), p(1.0, 48.1, 2.0)];
        let gj = to_geojson(&build(&pts, &[], chrono_tz::Europe::Paris));
        assert_eq!(gj["features"].as_array().unwrap().len(), 2);
        assert_eq!(gj["features"][0]["geometry"]["type"], "MultiLineString");
        assert_eq!(gj["features"][1]["properties"]["kind"], "last");
        assert_eq!(gj["stats"]["days"], 1);
        assert_eq!(gj["stats"]["distance_km"], 11.1);
    }

    #[test]
    fn empty_track() {
        let gj = to_geojson(&build(&[], &[], chrono_tz::Europe::Paris));
        assert_eq!(gj["features"].as_array().unwrap().len(), 0);
        assert_eq!(gj["stats"]["days"], 0);
    }
}
