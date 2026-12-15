//! Place names for a position (rename by place, `$P`), offline: a list of the world's
//! cities over 15 000 people with their regions and countries, built in
//! (`data/places.tsv.gz`, from GeoNames, CC BY 4.0; `tools/places.py` makes it).
//! Nothing is sent anywhere.
use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

/// Within this distance the nearest city names the place.
const CITY_KM: f64 = 30.0;
/// Within this distance the nearest city's region and country still do (else: the sea,
/// or nowhere near a city of the list).
const REGION_KM: f64 = 300.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// None: no city of the list near enough.
    pub city: Option<String>,
    pub region: Option<String>,
    pub country: Option<String>,
    /// The country's ISO code: "DE", "US".
    pub code: Option<String>,
}

/// The words a place format replaces.
pub const WORDS: [&str; 4] = ["city", "region", "country", "code"];

struct City {
    lat: f32,
    lon: f32,
    name: String,
    country: String,
    region: String,
}

struct Data {
    cities: Vec<City>,
    countries: HashMap<String, String>,
    regions: HashMap<String, String>,
}

fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut text = String::new();
        let _ = flate2::read::GzDecoder::new(&include_bytes!("../data/places.tsv.gz")[..]).read_to_string(&mut text);
        let mut d = Data { cities: Vec::new(), countries: HashMap::new(), regions: HashMap::new() };
        for l in text.lines() {
            let f: Vec<&str> = l.split('\t').collect();
            match f.as_slice() {
                ["C", code, name] => {
                    d.countries.insert(code.to_string(), name.to_string());
                }
                ["R", code, name] => {
                    d.regions.insert(code.to_string(), name.to_string());
                }
                ["P", lat, lon, name, country, region] => {
                    if let (Ok(lat), Ok(lon)) = (lat.parse::<f32>(), lon.parse::<f32>()) {
                        d.cities.push(City { lat: lat / 100.0, lon: lon / 100.0, name: name.to_string(), country: country.to_string(), region: region.to_string() });
                    }
                }
                _ => {}
            }
        }
        d
    })
}

/// Rough distance in km (good enough at city scale).
fn km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let x = (lon2 - lon1).rem_euclid(360.0);
    let x = x.min(360.0 - x) * ((lat1 + lat2) / 2.0).to_radians().cos();
    let y = lat2 - lat1;
    111.2 * (x * x + y * y).sqrt()
}

/// The place at a position (degrees; north and east positive).
pub fn at(lat: f64, lon: f64) -> Option<Place> {
    let d = data();
    let (dist, c) = d.cities.iter().map(|c| (km(lat, lon, c.lat as f64, c.lon as f64), c)).min_by(|a, b| a.0.total_cmp(&b.0))?;
    if dist > REGION_KM {
        return None;
    }
    Some(Place {
        city: (dist <= CITY_KM).then(|| c.name.clone()),
        region: d.regions.get(&format!("{}.{}", c.country, c.region)).cloned(),
        country: d.countries.get(&c.country).cloned(),
        code: (!c.country.is_empty()).then(|| c.country.clone()),
    })
}

/// A place written in `format`: the words `city`, `region`, `country` and `code` (the
/// country's ISO code, "DE") are replaced.
/// No city near: `city` is the region (then the country). What's missing, or already
/// said, is left out with the separator before it ("city, country" far from cities:
/// "Brandenburg, Germany"; at sea: "").
pub fn format(p: &Place, format: &str) -> String {
    // the format in pieces: text, word, text, word, … text
    let mut texts = vec![String::new()];
    let mut words: Vec<Option<String>> = Vec::new();
    let mut rest = format;
    while !rest.is_empty() {
        let word = WORDS.into_iter().find(|w| rest.starts_with(w));
        match word {
            Some(w) => {
                let v = match w {
                    "city" => p.city.clone().or_else(|| p.region.clone()).or_else(|| p.country.clone()),
                    "region" => p.region.clone().or_else(|| p.country.clone()),
                    "code" => p.code.clone(),
                    _ => p.country.clone(),
                };
                words.push(v);
                texts.push(String::new());
                rest = &rest[w.len()..];
            }
            None => {
                let c = rest.chars().next().expect("not empty");
                texts.last_mut().expect("one at least").push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    // said already: left out
    let mut said: Vec<String> = Vec::new();
    for w in words.iter_mut() {
        if let Some(v) = w {
            if said.contains(v) {
                *w = None;
            } else {
                said.push(v.clone());
            }
        }
    }
    if words.is_empty() {
        return format.to_string();
    }
    // a word brings the text before it, unless nothing was shown before it; the text
    // after the last word goes with it and its separator ("city (country)")
    let mut out = texts[0].clone();
    let mut shown_any = false;
    let mut last_joined = false;
    for (i, w) in words.iter().enumerate() {
        last_joined = false;
        if let Some(v) = w {
            if shown_any || i == 0 {
                if i > 0 {
                    out.push_str(&texts[i]);
                }
                last_joined = true;
            }
            out.push_str(v);
            shown_any = true;
        }
    }
    if last_joined {
        out.push_str(&texts[words.len()]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cities_regions_and_the_sea() {
        // central Berlin
        let p = at(52.517, 13.389).unwrap();
        assert_eq!(p.city.as_deref(), Some("Berlin"));
        assert_eq!(p.country.as_deref(), Some("Germany"));
        assert_eq!(p.code.as_deref(), Some("DE"));
        // Detroit
        let d = at(42.331, -83.046).unwrap();
        assert_eq!((d.city.as_deref(), d.code.as_deref()), (Some("Detroit"), Some("US")));
        // somewhere in rural Kansas, far from a city of the list: the region
        let k = at(38.8, -99.3).map(|p| (p.city.is_some(), p.region));
        assert!(matches!(k, Some((_, Some(ref r))) if r == "Kansas"), "{k:?}");
        // the middle of the Atlantic: nothing
        assert_eq!(at(30.0, -40.0), None);
    }

    #[test]
    fn formats() {
        let full = Place { city: Some("Potsdam".into()), region: Some("Brandenburg".into()), country: Some("Germany".into()), code: Some("DE".into()) };
        assert_eq!(format(&full, "city, code"), "Potsdam, DE");
        assert_eq!(format(&full, "city, country (code)"), "Potsdam, Germany (DE)");
        assert_eq!(format(&full, "code-city"), "DE-Potsdam");
        let rural = Place { city: None, ..full.clone() };
        assert_eq!(format(&full, "city"), "Potsdam");
        assert_eq!(format(&full, "city, country"), "Potsdam, Germany");
        assert_eq!(format(&full, "country-region-city"), "Germany-Brandenburg-Potsdam");
        assert_eq!(format(&rural, "city"), "Brandenburg", "no city: the region");
        assert_eq!(format(&rural, "city, region"), "Brandenburg", "said once");
        assert_eq!(format(&rural, "city (country)"), "Brandenburg (Germany)");
        assert_eq!(format(&Place::default(), "city, country"), "");
        assert_eq!(format(&Place { country: Some("Germany".into()), ..Default::default() }, "region, country"), "Germany");
    }
}
