use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

#[derive(Deserialize)]
struct PopulationEntry {
    insee: String,
    population: i32,
}

#[derive(Deserialize)]
struct TownHallEntry {
    #[serde(rename = "codeInsee")]
    insee: String,
    #[serde(rename = "CodePostal")]
    zip_code: String,
    #[serde(rename = "NomCommune")]
    name: String,
}

#[derive(Deserialize)]
struct ZipCodeEntry {
    insee: String,
    #[serde(rename = "zipcode")]
    zip_code: String,
    name: String,
}

struct CommuneIndex {
    population_by_insee: HashMap<String, i32>,
    insee_by_place: HashMap<(String, String), String>,
}

static COMMUNE_INDEX: OnceLock<CommuneIndex> = OnceLock::new();

#[derive(Debug, PartialEq)]
pub struct Commune {
    pub insee: Option<String>,
    pub population: Option<i32>,
    pub key: Option<String>,
}

pub fn locate(source_key: Option<&str>, zip_code: &str, city: &str) -> Commune {
    let index = COMMUNE_INDEX.get_or_init(CommuneIndex::load);
    let place = (zip_code.trim().to_string(), normalized(city));
    let insee = source_key
        .map(insee_of_source_key)
        .filter(|insee| index.population_by_insee.contains_key(*insee))
        .or_else(|| index.insee_by_place.get(&place).map(String::as_str));
    Commune {
        insee: insee.map(str::to_string),
        population: insee
            .and_then(|insee| index.population_by_insee.get(insee))
            .copied(),
        key: insee.map(str::to_string).or_else(|| place_key(&place)),
    }
}

fn place_key((zip_code, name): &(String, String)) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    Some(format!("{zip_code} {name}").trim().to_string())
}

impl CommuneIndex {
    fn load() -> Self {
        let population_by_insee =
            rows::<PopulationEntry>(include_str!("../../resources/commune_population.csv"), b',')
                .map(|entry| (entry.insee, entry.population))
                .collect();
        let town_halls = rows::<TownHallEntry>(include_str!("../../resources/mairies.csv"), b',')
            .map(|entry| ((entry.zip_code, normalized(&entry.name)), entry.insee));
        let zip_codes = rows::<ZipCodeEntry>(include_str!("../../resources/cities_fr.csv"), b';')
            .map(|entry| ((entry.zip_code, normalized(&entry.name)), entry.insee));
        CommuneIndex {
            population_by_insee,
            insee_by_place: zip_codes.chain(town_halls).collect(),
        }
    }
}

fn rows<T: serde::de::DeserializeOwned>(
    data: &'static str,
    delimiter: u8,
) -> impl Iterator<Item = T> {
    csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .from_reader(data.as_bytes())
        .into_deserialize::<T>()
        .filter_map(|row| row.ok())
}

// Les clés de source sont « mairie:48095 » ou « bnlc:48095-C-001 » : le code INSEE ouvre l'identifiant.
fn insee_of_source_key(key: &str) -> &str {
    let id = key.split_once(':').map_or(key, |(_, id)| id);
    id.split('-').next().unwrap_or(id)
}

// Les sources écrivent une même commune « Saint-Étienne-du-Valdonnez » ou « ST ETIENNE DU VALDONNEZ ».
fn normalized(name: &str) -> String {
    name.nfd()
        .filter(|character| !unicode_normalization::char::is_combining_mark(*character))
        .map(|character| {
            if character.is_alphanumeric() {
                character.to_ascii_uppercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .map(|word| match word {
            "SAINT" => "ST",
            "SAINTE" => "STE",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn population(source_key: Option<&str>, zip_code: &str, city: &str) -> Option<i32> {
        locate(source_key, zip_code, city).population
    }

    fn key(source_key: Option<&str>, zip_code: &str, city: &str) -> Option<String> {
        locate(source_key, zip_code, city).key
    }

    #[test]
    fn a_town_hall_gets_the_population_of_its_insee_code() {
        assert_eq!(population(Some("mairie:48095"), "", ""), Some(12464));
    }

    #[test]
    fn a_carpool_area_gets_the_population_of_the_insee_code_opening_its_identifier() {
        assert_eq!(population(Some("bnlc:48095-C-001"), "", ""), Some(12464));
    }

    #[test]
    fn a_point_without_source_gets_the_population_of_its_zip_code_and_city() {
        assert_eq!(
            population(None, "48400", "Florac-Trois-Rivières"),
            Some(2100)
        );
    }

    #[test]
    fn saint_is_recognised_however_it_is_written() {
        assert_eq!(
            population(None, "48000", "Saint-Étienne-du-Valdonnez"),
            population(Some("mairie:48147"), "", "")
        );
        assert!(population(Some("mairie:48147"), "", "").is_some());
    }

    #[test]
    fn a_source_key_without_insee_code_falls_back_on_the_zip_code_and_city() {
        assert_eq!(
            population(Some("liane:michel-labrousse"), "48320", "Ispagnac"),
            Some(895)
        );
    }

    #[test]
    fn an_unknown_commune_has_no_population() {
        assert_eq!(population(None, "00000", "Nulle-Part"), None);
        assert_eq!(population(None, "", ""), None);
    }

    #[test]
    fn a_known_commune_is_keyed_by_its_insee_code_however_its_name_is_written() {
        let from_source = locate(Some("mairie:48147"), "", "");
        assert_eq!(from_source.insee.as_deref(), Some("48147"));
        assert_eq!(from_source.key.as_deref(), Some("48147"));
        assert_eq!(
            key(None, "48000", "St-Étienne-du-Valdonnez"),
            from_source.key
        );
        assert_eq!(
            key(None, "48000", "SAINT ETIENNE DU VALDONNEZ"),
            from_source.key
        );
    }

    #[test]
    fn an_unknown_commune_is_keyed_by_its_zip_code_and_normalized_name() {
        let commune = locate(None, "00000", "Nulle-Part-lès-Bains");
        assert_eq!(commune.insee, None);
        assert_eq!(commune.key.as_deref(), Some("00000 NULLE PART LES BAINS"));
        assert_eq!(key(None, "00000", "NULLE PART LÈS BAINS"), commune.key);
    }

    #[test]
    fn a_point_without_commune_has_no_key() {
        assert_eq!(key(None, "48000", ""), None);
        assert_eq!(key(Some("liane:michel-labrousse"), "", " "), None);
    }
}
