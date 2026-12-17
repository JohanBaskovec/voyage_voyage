//! Statistiques du voyage, calculées à partir des positions déjà publiques :
//! kilomètres par jour, départements traversés et où l'on a dormi, records.
//! Les positions situées dans une zone floue ne comptent pas (sauf pour les
//! kilomètres, qui ne disent pas où l'on est).

use std::collections::BTreeMap;

use chrono::{NaiveDate, NaiveTime, TimeZone};
use chrono_tz::Tz;
use serde::Serialize;

use crate::departements;
use crate::matching::Paths;
use crate::track::{self, RawPoint, Zone, haversine_m};

/// La nuit compte pour le département où l'on est à cette heure-là.
const NIGHT_HOUR: u32 = 3;
/// Sans aucune position dans les 24 h qui précèdent 3 h du matin (téléphone
/// éteint, suivi arrêté), on ne sait pas où l'on a dormi.
const NIGHT_MAX_GAP_MS: i64 = 24 * 3_600_000;
/// Un « séjour » : on reste à moins de cette distance du point d'arrivée.
const STAY_RADIUS_M: f64 = 2_000.0;
/// Des nuits de suite à moins de cette distance : un seul endroit (camping,
/// gîte), une seule tente sur la carte.
const SAME_PLACE_M: f64 = 500.0;
/// Le GPS des téléphones donne la hauteur au-dessus de l'ellipsoïde WGS84,
/// environ 50 m au-dessus du niveau de la mer en France (le géoïde).
const GEOID_HEIGHT_FRANCE_M: f64 = 50.0;
/// Au-delà, l'altitude d'un point n'est pas prise en compte.
const ALTITUDE_MAX_ACCURACY_M: f64 = 30.0;

#[derive(Debug, Serialize, PartialEq)]
pub struct Stats {
    pub first_date: Option<NaiveDate>,
    pub last_date: Option<NaiveDate>,
    /// Jours de voyage, du départ au dernier jour publié.
    pub days: i64,
    pub distance_km: f64,
    /// Mètres montés à pied et à vélo (0 sans les altitudes du terrain).
    pub climb_m: f64,
    pub posts: i64,
    pub photos: i64,
    pub videos: i64,
    pub departements: Departements,
    /// Un élément par jour, du premier au dernier, y compris les jours à 0 km.
    pub daily: Vec<DailyKm>,
    pub records: Records,
    /// Où l'on a dormi (hors zones floues), dans l'ordre.
    pub nights: Vec<NightPlace>,
}

/// Un endroit où l'on a dormi une ou plusieurs nuits de suite.
#[derive(Debug, Serialize, PartialEq)]
pub struct NightPlace {
    pub lat: f64,
    pub lon: f64,
    /// Le soir de la première nuit.
    pub from: NaiveDate,
    pub nights: usize,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Departements {
    pub total: usize,
    /// Départements où l'on est passé (y compris ceux où l'on a dormi).
    pub crossed: usize,
    pub slept: usize,
    pub list: Vec<DepartementVisit>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct DepartementVisit {
    pub code: String,
    pub name: String,
    /// "slept" ou "crossed".
    pub status: &'static str,
    pub first_date: NaiveDate,
    /// Nombre de jours différents passés (au moins un moment) dans le département.
    pub days: usize,
    pub nights: usize,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct DailyKm {
    pub date: NaiveDate,
    pub km: f64,
    /// Mètres montés à pied et à vélo ce jour-là.
    #[serde(skip_serializing_if = "is_zero")]
    pub climb_m: f64,
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

#[derive(Debug, Serialize, PartialEq, Default)]
pub struct Records {
    pub longest_day: Option<DailyKm>,
    /// Le jour où l'on a le plus monté, à pied et à vélo.
    pub biggest_climb: Option<DailyKm>,
    pub highest: Option<Place>,
    pub north: Option<Place>,
    pub south: Option<Place>,
    pub east: Option<Place>,
    pub west: Option<Place>,
    pub longest_stay: Option<Stay>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    pub date: NaiveDate,
    pub departement: Option<String>,
    /// Altitude au-dessus du niveau de la mer, arrondie à 10 m (record
    /// d'altitude seulement).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude_m: Option<f64>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Stay {
    pub lat: f64,
    pub lon: f64,
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub nights: usize,
    pub departement: Option<String>,
}

/// Ce qui ne vient pas des positions.
#[derive(Debug, Default, Clone, Copy)]
pub struct Extra {
    /// Date de départ choisie dans l'appli : le compteur de jours part de là.
    pub trip_start: Option<NaiveDate>,
    pub posts: i64,
    pub photos: i64,
    pub videos: i64,
}

/// `points` : positions brutes déjà limitées à la période publique, triées.
pub fn compute(points: &[RawPoint], zones: &[Zone], tz: Tz, extra: Extra, paths: &Paths) -> Stats {
    let date_of = |t: i64| local_date(t, tz);
    // Mesures assez précises : elles disent que le téléphone suivait bien.
    let alive: Vec<i64> = points
        .iter()
        .filter(|p| p.lat.is_finite() && p.lon.is_finite())
        .filter(|p| p.accuracy.is_none_or(|a| a <= track::MAX_ACCURACY_M))
        .map(|p| p.recorded_at)
        .collect();
    let cleaned = track::clean(points);
    let hidden = |p: &RawPoint| zones.iter().any(|z| z.contains(p.lat, p.lon));

    // Département de chaque position nettoyée (None : zone floue ou étranger).
    let mut hint = None;
    let dep_of: Vec<Option<usize>> = cleaned
        .iter()
        .map(|p| {
            if hidden(p) {
                return None;
            }
            let d = departements::locate(p.lat, p.lon, hint);
            hint = d.or(hint);
            d
        })
        .collect();

    // Kilomètres par jour : chaque morceau compte pour le jour où il se termine.
    let mut per_day: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    for w in cleaned.windows(2) {
        *per_day.entry(date_of(w[1].recorded_at)).or_default() += paths.leg_length_m(&w[0], &w[1]);
    }
    // Les jours sans déplacement comptent aussi : on prend toutes les
    // mesures, pas seulement les points gardés pour le tracé.
    let first_date = alive.first().map(|&t| date_of(t));
    let last_date = alive.last().map(|&t| date_of(t));
    let mut daily = Vec::new();
    if let (Some(a), Some(b)) = (first_date, last_date) {
        for d in a.iter_days().take_while(|d| *d <= b) {
            let m = per_day.get(&d).copied().unwrap_or(0.0);
            daily.push(DailyKm {
                date: d,
                km: round1(m / 1000.0),
                climb_m: 0.0,
            });
        }
    }

    // Nuits : où était-on à 3 h du matin ?
    let mut nights: Vec<(i64, usize)> = Vec::new(); // (instant, index dans cleaned)
    if let (Some(a), Some(b)) = (first_date, last_date) {
        for d in a.iter_days().skip(1).take_while(|d| *d <= b) {
            let Some(t3) = tz
                .from_local_datetime(
                    &d.and_time(NaiveTime::from_hms_opt(NIGHT_HOUR, 0, 0).unwrap()),
                )
                .earliest()
                .map(|dt| dt.timestamp_millis())
            else {
                continue;
            };
            let before = alive.partition_point(|&t| t <= t3);
            let awake_before = before > 0 && t3 - alive[before - 1] <= NIGHT_MAX_GAP_MS;
            let goes_on = before < alive.len();
            let at = cleaned.partition_point(|p| p.recorded_at <= t3);
            if awake_before && goes_on && at > 0 {
                nights.push((t3, at - 1));
            }
        }
    }

    // Départements.
    struct Visit {
        first: NaiveDate,
        dates: std::collections::BTreeSet<NaiveDate>,
        nights: usize,
    }
    let mut visits: BTreeMap<usize, Visit> = BTreeMap::new();
    for (p, d) in cleaned.iter().zip(&dep_of) {
        if let Some(d) = *d {
            let date = date_of(p.recorded_at);
            let v = visits.entry(d).or_insert_with(|| Visit {
                first: date,
                dates: Default::default(),
                nights: 0,
            });
            v.dates.insert(date);
        }
    }
    for &(_, i) in &nights {
        if let Some(d) = dep_of[i]
            && let Some(v) = visits.get_mut(&d)
        {
            v.nights += 1;
        }
    }
    let all = &*departements::ALL;
    let list: Vec<DepartementVisit> = visits
        .into_iter()
        .map(|(i, v)| DepartementVisit {
            code: all[i].code.clone(),
            name: all[i].name.clone(),
            status: if v.nights > 0 { "slept" } else { "crossed" },
            first_date: v.first,
            days: v.dates.len(),
            nights: v.nights,
        })
        .collect();
    let departements = Departements {
        total: all.len(),
        crossed: list.len(),
        slept: list.iter().filter(|v| v.nights > 0).count(),
        list,
    };

    // Records.
    let dep_name = |i: usize| dep_of[i].map(|d| all[d].name.clone());
    let place = |i: usize| Place {
        lat: cleaned[i].lat,
        lon: cleaned[i].lon,
        date: date_of(cleaned[i].recorded_at),
        departement: dep_name(i),
        altitude_m: None,
    };
    let visible: Vec<usize> = (0..cleaned.len())
        .filter(|&i| !hidden(&cleaned[i]))
        .collect();
    let extreme = |key: &dyn Fn(&RawPoint) -> f64| {
        visible
            .iter()
            .copied()
            .max_by(|&a, &b| key(&cleaned[a]).total_cmp(&key(&cleaned[b])))
            .map(place)
    };

    let mut records = Records {
        longest_day: daily
            .iter()
            .filter(|d| d.km > 0.0)
            .max_by(|a, b| a.km.total_cmp(&b.km))
            .map(|d| DailyKm {
                date: d.date,
                km: d.km,
                climb_m: 0.0,
            }),
        north: extreme(&|p| p.lat),
        south: extreme(&|p| -p.lat),
        east: extreme(&|p| p.lon),
        west: extreme(&|p| -p.lon),
        ..Default::default()
    };

    // Altitude : la médiane de trois points de suite, pour qu'un point
    // aberrant isolé ne fasse pas un record.
    let with_altitude: Vec<usize> = visible
        .iter()
        .copied()
        .filter(|&i| {
            cleaned[i].altitude.is_some_and(f64::is_finite)
                && cleaned[i]
                    .accuracy
                    .is_some_and(|a| a <= ALTITUDE_MAX_ACCURACY_M)
        })
        .collect();
    records.highest = with_altitude
        .windows(3)
        .map(|w| {
            let alt = |i: usize| cleaned[i].altitude.unwrap_or(f64::MIN);
            let mut sorted = [w[0], w[1], w[2]];
            sorted.sort_by(|&a, &b| alt(a).total_cmp(&alt(b)));
            (sorted[1], alt(sorted[1]))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, alt)| Place {
            altitude_m: Some(((alt - GEOID_HEIGHT_FRANCE_M) / 10.0).round() * 10.0),
            ..place(i)
        });

    // Le plus long séjour : on reste près du point d'arrivée ; il se termine
    // au premier point visible trop loin.
    let mut best: Option<Stay> = None;
    let mut start = 0;
    while start < visible.len() {
        let anchor = &cleaned[visible[start]];
        let mut end = start + 1;
        while end < visible.len()
            && haversine_m(
                anchor.lat,
                anchor.lon,
                cleaned[visible[end]].lat,
                cleaned[visible[end]].lon,
            ) <= STAY_RADIUS_M
        {
            end += 1;
        }
        let from = anchor.recorded_at;
        let until = visible
            .get(end)
            .map(|&i| cleaned[i].recorded_at)
            .unwrap_or_else(|| cleaned[visible[end - 1]].recorded_at);
        let count = nights
            .iter()
            .filter(|&&(t, i)| t >= from && t <= until && !hidden(&cleaned[i]))
            .count();
        if count > 0 && best.as_ref().is_none_or(|b| count > b.nights) {
            best = Some(Stay {
                lat: anchor.lat,
                lon: anchor.lon,
                from: date_of(from),
                to: date_of(until),
                nights: count,
                departement: dep_name(visible[start]),
            });
        }
        start = end;
    }
    records.longest_stay = best;

    // Les nuits, pour la carte : une tente par endroit.
    let mut night_places: Vec<NightPlace> = Vec::new();
    let mut last_evening: Option<NaiveDate> = None;
    for &(t, i) in &nights {
        let p = &cleaned[i];
        let evening = date_of(t).pred_opt().unwrap_or_default();
        if hidden(p) {
            last_evening = None;
            continue;
        }
        let same = night_places.last().is_some_and(|n| {
            last_evening.and_then(|e| e.succ_opt()) == Some(evening)
                && haversine_m(n.lat, n.lon, p.lat, p.lon) <= SAME_PLACE_M
        });
        if same {
            night_places.last_mut().unwrap().nights += 1;
        } else {
            night_places.push(NightPlace {
                lat: round5(p.lat),
                lon: round5(p.lon),
                from: evening,
                nights: 1,
            });
        }
        last_evening = Some(evening);
    }

    // Le jour 1 est la date de départ, si elle est choisie. Sans aucune
    // position publiée (avant le départ), il n'y a rien à compter.
    let day_one = first_date.map(|f| extra.trip_start.map_or(f, |t| t.min(f)));
    let days = match (day_one, last_date) {
        (Some(a), Some(b)) if b >= a => (b - a).num_days() + 1,
        _ => 0,
    };

    Stats {
        first_date: day_one,
        last_date,
        days,
        distance_km: round1(paths.length_m(&cleaned) / 1000.0),
        climb_m: 0.0,
        posts: extra.posts,
        photos: extra.photos,
        videos: extra.videos,
        departements,
        daily,
        records,
        nights: night_places,
    }
}

fn local_date(t: i64, tz: Tz) -> NaiveDate {
    tz.timestamp_millis_opt(t)
        .single()
        .map(|dt| dt.date_naive())
        .unwrap_or_default()
}

/// Ajoute le dénivelé de chaque jour (mètres montés, voir `elevation`),
/// arrondi à 10 m.
pub fn add_climbs(stats: &mut Stats, per_day: &BTreeMap<NaiveDate, f64>) {
    let round10 = |m: f64| (m / 10.0).round() * 10.0;
    for d in &mut stats.daily {
        d.climb_m = per_day.get(&d.date).copied().map_or(0.0, round10);
    }
    stats.climb_m = round10(per_day.values().sum());
    stats.records.biggest_climb = stats
        .daily
        .iter()
        .filter(|d| d.climb_m > 0.0)
        .max_by(|a, b| a.climb_m.total_cmp(&b.climb_m))
        .map(|d| DailyKm {
            date: d.date,
            km: d.km,
            climb_m: d.climb_m,
        });
    if let Some(l) = &mut stats.records.longest_day {
        l.climb_m = per_day.get(&l.date).copied().map_or(0.0, round10);
    }
}

fn round5(x: f64) -> f64 {
    (x * 1e5).round() / 1e5
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::Paris;

    const MIN: i64 = 60_000;

    fn at(day: u32, h: u32, m: u32) -> i64 {
        Paris
            .with_ymd_and_hms(2027, 1, day, h, m, 0)
            .unwrap()
            .timestamp_millis()
    }

    fn pt(t: i64, lat: f64, lon: f64) -> RawPoint {
        RawPoint {
            recorded_at: t,
            lat,
            lon,
            accuracy: Some(10.0),
            altitude: Some(150.0),
            speed: None,
            activity: None,
        }
    }

    /// Un trajet en ligne droite, un point toutes les 2 minutes.
    fn drive(out: &mut Vec<RawPoint>, from: (f64, f64), to: (f64, f64), start: i64, minutes: i64) {
        for k in 0..=minutes / 2 {
            let f = (k * 2) as f64 / minutes as f64;
            out.push(pt(
                start + k * 2 * MIN,
                from.0 + (to.0 - from.0) * f,
                from.1 + (to.1 - from.1) * f,
            ));
        }
    }

    /// Immobile : un point (« battement de cœur ») toutes les 30 minutes.
    fn stay(out: &mut Vec<RawPoint>, place: (f64, f64), from: i64, until: i64) {
        let mut t = from;
        while t <= until {
            out.push(pt(t, place.0, place.1));
            t += 30 * MIN;
        }
    }

    const PARIS: (f64, f64) = (48.8566, 2.3522);
    const ORLEANS: (f64, f64) = (47.9030, 1.9093);
    const BLOIS: (f64, f64) = (47.5861, 1.3359);
    const TOURS: (f64, f64) = (47.3941, 0.6848);

    /// Le 5 janvier Paris → Orléans (une nuit), le 6 Orléans → Tours par
    /// Blois (deux nuits), départ de Tours le 8 au matin.
    fn trip() -> Vec<RawPoint> {
        let mut p = Vec::new();
        drive(&mut p, PARIS, ORLEANS, at(5, 10, 0), 90);
        stay(&mut p, ORLEANS, at(5, 12, 0), at(6, 9, 0));
        drive(&mut p, ORLEANS, BLOIS, at(6, 10, 0), 50);
        drive(&mut p, BLOIS, TOURS, at(6, 14, 0), 50);
        stay(&mut p, TOURS, at(6, 15, 0), at(8, 9, 0));
        drive(&mut p, TOURS, (47.30, 0.40), at(8, 10, 0), 20);
        p
    }

    fn visit<'a>(s: &'a Stats, code: &str) -> Option<&'a DepartementVisit> {
        s.departements.list.iter().find(|v| v.code == code)
    }

    #[test]
    fn days_kilometres_and_departements() {
        let s = compute(&trip(), &[], Paris, Extra::default(), &Paths::default());
        assert_eq!(s.days, 4);
        assert_eq!(s.daily.len(), 4);
        assert_eq!(s.daily[2].km, 0.0); // le 7 : on ne bouge pas de Tours
        let total: f64 = s.daily.iter().map(|d| d.km).sum();
        assert!(
            (total - s.distance_km).abs() < 0.5,
            "{total} {}",
            s.distance_km
        );
        assert!((s.distance_km - 230.0).abs() < 30.0, "{}", s.distance_km);
        let longest = s.records.longest_day.as_ref().unwrap();
        let max = s.daily.iter().map(|d| d.km).fold(0.0, f64::max);
        assert_eq!(longest.km, max);
        assert!(longest.km > 100.0);

        // Nuits : Orléans (Loiret) une fois, Tours (Indre-et-Loire) deux fois.
        assert_eq!(visit(&s, "45").unwrap().nights, 1);
        assert_eq!(visit(&s, "37").unwrap().nights, 2);
        assert_eq!(visit(&s, "37").unwrap().status, "slept");
        // Traversés sans y dormir.
        for code in ["75", "91", "41"] {
            let v = visit(&s, code).unwrap_or_else(|| panic!("{code} manquant"));
            assert_eq!(v.status, "crossed", "{code}");
        }
        assert_eq!(s.departements.slept, 2);
        // Sur la carte : une tente à Orléans (1 nuit), une à Tours (2 nuits).
        let tents: Vec<(String, usize)> = s
            .nights
            .iter()
            .map(|n| (n.from.to_string(), n.nights))
            .collect();
        assert_eq!(
            tents,
            vec![("2027-01-05".into(), 1), ("2027-01-06".into(), 2)]
        );
        assert!(haversine_m(s.nights[1].lat, s.nights[1].lon, TOURS.0, TOURS.1) < 500.0);
        assert_eq!(s.departements.crossed, s.departements.list.len());
        assert_eq!(s.departements.total, 96);

        let stay = s.records.longest_stay.as_ref().unwrap();
        assert_eq!(stay.nights, 2);
        assert_eq!(stay.departement.as_deref(), Some("Indre-et-Loire"));
        assert_eq!(stay.from.to_string(), "2027-01-06");
        assert_eq!(stay.to.to_string(), "2027-01-08");

        let north = s.records.north.as_ref().unwrap();
        assert_eq!(north.departement.as_deref(), Some("Paris"));
        let west = s.records.west.as_ref().unwrap();
        assert_eq!(west.date.to_string(), "2027-01-08");
    }

    #[test]
    fn no_night_without_positions_around_it() {
        // Le suivi s'arrête le 5 à 20 h et ne reprend que le 7 à 20 h. La nuit
        // du 5 au 6 est connue (dernière position 7 h avant) ; celle du 6 au
        // 7 non (plus de 24 h sans position avant 3 h).
        let mut p = Vec::new();
        drive(&mut p, PARIS, ORLEANS, at(5, 10, 0), 90);
        stay(&mut p, ORLEANS, at(5, 12, 0), at(5, 20, 0));
        stay(&mut p, ORLEANS, at(7, 20, 0), at(7, 21, 0));
        let s = compute(&p, &[], Paris, Extra::default(), &Paths::default());
        assert_eq!(visit(&s, "45").unwrap().nights, 1);

        // Et la dernière nuit publiée ne compte pas tant qu'on ne sait pas
        // si le voyage a continué après.
        let mut p = Vec::new();
        drive(&mut p, PARIS, ORLEANS, at(5, 10, 0), 90);
        stay(&mut p, ORLEANS, at(5, 12, 0), at(5, 23, 0));
        let s = compute(&p, &[], Paris, Extra::default(), &Paths::default());
        assert_eq!(visit(&s, "45").unwrap().nights, 0);
    }

    #[test]
    fn privacy_zones_hide_nights_and_records() {
        let zone = Zone {
            lat: TOURS.0,
            lon: TOURS.1,
            radius_m: 1_000.0,
        };
        let s = compute(&trip(), &[zone], Paris, Extra::default(), &Paths::default());
        let tours = visit(&s, "37").unwrap();
        assert_eq!(tours.nights, 0);
        // Pas de tente dans la zone floue.
        assert_eq!(s.nights.len(), 1);
        assert_eq!(tours.status, "crossed");
        let stay = s.records.longest_stay.as_ref().unwrap();
        assert_eq!(stay.departement.as_deref(), Some("Loiret"));
        // Les kilomètres, eux, ne changent pas.
        let without = compute(&trip(), &[], Paris, Extra::default(), &Paths::default());
        assert_eq!(s.distance_km, without.distance_km);
    }

    #[test]
    fn altitude_ignores_isolated_spikes() {
        let mut p = trip();
        let n = p.len();
        p[n / 2].altitude = Some(4_800.0); // un point aberrant
        p[10].altitude = Some(420.0);
        p[11].altitude = Some(430.0);
        p[12].altitude = Some(425.0);
        let s = compute(&p, &[], Paris, Extra::default(), &Paths::default());
        let high = s.records.highest.as_ref().unwrap();
        // Médiane 425 m au-dessus de l'ellipsoïde, moins ~50 m de géoïde.
        assert_eq!(high.altitude_m, Some(380.0));
        assert_eq!(high.lat, p[12].lat);
    }

    #[test]
    fn trip_start_sets_day_one() {
        let start = NaiveDate::from_ymd_opt(2027, 1, 3).unwrap();
        let extra = Extra {
            trip_start: Some(start),
            posts: 2,
            photos: 5,
            videos: 1,
        };
        let s = compute(&trip(), &[], Paris, extra, &Paths::default());
        assert_eq!(s.days, 6);
        assert_eq!(s.first_date, Some(start));
        assert_eq!((s.posts, s.photos, s.videos), (2, 5, 1));
    }

    #[test]
    fn empty() {
        // Date de départ choisie, mais rien de publié encore.
        let extra = Extra {
            trip_start: NaiveDate::from_ymd_opt(2027, 1, 3),
            ..Extra::default()
        };
        let s = compute(&[], &[], Paris, extra, &Paths::default());
        assert_eq!(s.first_date, None);
        assert_eq!(s.days, 0);
        assert!(s.daily.is_empty());
        assert_eq!(s.departements.crossed, 0);
        assert_eq!(s.records, Records::default());
    }

    #[test]
    fn climbs_per_day_total_and_record() {
        let mut s = compute(&trip(), &[], Paris, Extra::default(), &Paths::default());
        assert_eq!(s.climb_m, 0.0);
        let day = |d| NaiveDate::from_ymd_opt(2027, 1, d).unwrap();
        let climbs = BTreeMap::from([(day(5), 123.4), (day(6), 456.0)]);
        add_climbs(&mut s, &climbs);
        assert_eq!(s.climb_m, 580.0);
        let per_day: Vec<f64> = s.daily.iter().map(|d| d.climb_m).collect();
        assert_eq!(per_day, [120.0, 460.0, 0.0, 0.0]);
        let best = s.records.biggest_climb.as_ref().unwrap();
        assert_eq!((best.date, best.climb_m), (day(6), 460.0));
        // Les jours sans montée n'en parlent pas.
        let json = serde_json::to_value(&s).unwrap();
        assert!(json["daily"][2].get("climb_m").is_none());
        assert_eq!(json["daily"][1]["climb_m"], 460.0);
    }
}
