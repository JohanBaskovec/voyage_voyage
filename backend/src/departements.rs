//! Les 96 départements de France métropolitaine : dans lequel se trouve une
//! position ? Contours simplifiés de l'IGN (Admin Express, Licence ouverte),
//! intégrés au programme (`static/departements.geojson`, aussi servi au site).

use std::sync::LazyLock;

use serde::Deserialize;

pub struct Departement {
    pub code: String,
    pub name: String,
    /// Polygones → anneaux (le premier est le contour, les suivants des
    /// trous) → points (lon, lat).
    polygons: Vec<Vec<Vec<(f64, f64)>>>,
    /// min_lon, min_lat, max_lon, max_lat
    bbox: (f64, f64, f64, f64),
}

/// Les contours simplifiés coupent parfois un bout de plage ou de port :
/// un point hors de tout département mais à moins de cette distance de l'un
/// d'eux lui est rattaché (mètres).
const COAST_TOLERANCE_M: f64 = 3_000.0;
/// La même distance, en degrés (large), pour écarter vite les départements loin.
const COAST_TOLERANCE_DEG: f64 = 0.05;

const METERS_PER_DEGREE: f64 = 111_195.0;

pub static ALL: LazyLock<Vec<Departement>> = LazyLock::new(|| {
    let file = crate::web::Assets::get("departements.geojson")
        .expect("static/departements.geojson manquant");
    parse(&file.data).expect("static/departements.geojson illisible")
});

#[derive(Deserialize)]
struct Collection {
    features: Vec<Feature>,
}
#[derive(Deserialize)]
struct Feature {
    properties: Properties,
    geometry: Geometry,
}
#[derive(Deserialize)]
struct Properties {
    code: String,
    nom: String,
}
#[derive(Deserialize)]
struct Geometry {
    coordinates: Vec<Vec<Vec<[f64; 2]>>>,
}

fn parse(data: &[u8]) -> anyhow::Result<Vec<Departement>> {
    let collection: Collection = serde_json::from_slice(data)?;
    Ok(collection
        .features
        .into_iter()
        .map(|f| {
            let polygons: Vec<Vec<Vec<(f64, f64)>>> = f
                .geometry
                .coordinates
                .into_iter()
                .map(|poly| {
                    poly.into_iter()
                        .map(|ring| ring.into_iter().map(|[x, y]| (x, y)).collect())
                        .collect()
                })
                .collect();
            let mut bbox = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
            for &(x, y) in polygons.iter().flatten().flatten() {
                bbox = (bbox.0.min(x), bbox.1.min(y), bbox.2.max(x), bbox.3.max(y));
            }
            Departement {
                code: f.properties.code,
                name: f.properties.nom,
                polygons,
                bbox,
            }
        })
        .collect())
}

impl Departement {
    fn in_bbox(&self, lat: f64, lon: f64, margin: f64) -> bool {
        lon >= self.bbox.0 - margin
            && lat >= self.bbox.1 - margin
            && lon <= self.bbox.2 + margin
            && lat <= self.bbox.3 + margin
    }

    pub fn contains(&self, lat: f64, lon: f64) -> bool {
        self.in_bbox(lat, lon, 0.0)
            && self.polygons.iter().any(|poly| {
                let mut rings = poly.iter();
                rings
                    .next()
                    .is_some_and(|outer| ring_contains(outer, lon, lat))
                    && !rings.any(|hole| ring_contains(hole, lon, lat))
            })
    }

    /// Distance approximative (mètres) entre le point et le bord le plus proche.
    fn distance_to_edge_m(&self, lat: f64, lon: f64) -> f64 {
        let kx = lat.to_radians().cos();
        let mut best = f64::MAX;
        for ring in self.polygons.iter().flatten() {
            for w in ring.windows(2) {
                let (ax, ay) = ((w[0].0 - lon) * kx, w[0].1 - lat);
                let (bx, by) = ((w[1].0 - lon) * kx, w[1].1 - lat);
                let (dx, dy) = (bx - ax, by - ay);
                let len2 = dx * dx + dy * dy;
                let t = if len2 == 0.0 {
                    0.0
                } else {
                    (-(ax * dx + ay * dy) / len2).clamp(0.0, 1.0)
                };
                let (px, py) = (ax + t * dx, ay + t * dy);
                best = best.min(px * px + py * py);
            }
        }
        // Degrés de latitude → mètres.
        best.sqrt() * METERS_PER_DEGREE
    }
}

/// Règle pair-impair : le point est dedans si une demi-droite partant de lui
/// coupe le contour un nombre impair de fois.
fn ring_contains(ring: &[(f64, f64)], x: f64, y: f64) -> bool {
    let mut inside = false;
    let n = ring.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = ring[i];
        let (xj, yj) = ring[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Index (dans [`ALL`]) du département où se trouve la position, ou `None`
/// hors de France métropolitaine. `hint` : le département du point
/// précédent, essayé en premier (on en change rarement).
pub fn locate(lat: f64, lon: f64, hint: Option<usize>) -> Option<usize> {
    let all = &*ALL;
    if let Some(h) = hint
        && all.get(h).is_some_and(|d| d.contains(lat, lon))
    {
        return hint;
    }
    if let Some(i) = all.iter().position(|d| d.contains(lat, lon)) {
        return Some(i);
    }
    all.iter()
        .enumerate()
        .filter(|(_, d)| d.in_bbox(lat, lon, COAST_TOLERANCE_DEG))
        .map(|(i, d)| (i, d.distance_to_edge_m(lat, lon)))
        .filter(|&(_, m)| m <= COAST_TOLERANCE_M)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(lat: f64, lon: f64) -> Option<&'static str> {
        locate(lat, lon, None).map(|i| ALL[i].code.as_str())
    }

    #[test]
    fn all_departements_are_loaded() {
        assert_eq!(ALL.len(), 96);
        assert!(
            ALL.iter()
                .any(|d| d.code == "2A" && d.name == "Corse-du-Sud")
        );
    }

    #[test]
    fn cities() {
        assert_eq!(code(48.8566, 2.3522), Some("75")); // Paris
        assert_eq!(code(43.2951, -0.3708), Some("64")); // Pau
        assert_eq!(code(45.7640, 4.8357), Some("69")); // Lyon
        assert_eq!(code(48.3904, -4.4861), Some("29")); // Brest
        assert_eq!(code(41.9192, 8.7386), Some("2A")); // Ajaccio
        assert_eq!(code(42.6976, 9.4509), Some("2B")); // Bastia
        assert_eq!(code(45.9237, 6.8694), Some("74")); // Chamonix
        assert_eq!(code(43.7102, 7.2620), Some("06")); // Nice
    }

    #[test]
    fn hint_is_only_a_shortcut() {
        let paris = locate(48.8566, 2.3522, None);
        assert_eq!(locate(43.2951, -0.3708, paris), code_index("64"));
    }

    fn code_index(c: &str) -> Option<usize> {
        ALL.iter().position(|d| d.code == c)
    }

    #[test]
    fn coast_and_abroad() {
        // Bout de la digue de Saint-Jean-de-Luz, hors du contour simplifié ou
        // pas : toujours dans les Pyrénées-Atlantiques.
        assert_eq!(code(43.3955, -1.6820), Some("64"));
        // Plage de Biarritz.
        assert_eq!(code(43.4830, -1.5650), Some("64"));
        // En mer, loin des côtes, et à l'étranger.
        assert_eq!(code(46.0, -3.0), None);
        assert_eq!(code(41.3851, 2.1734), None); // Barcelone
        assert_eq!(code(46.2044, 6.1432), None); // Genève
    }
}
