//! Крупные постеры с Shikimori: на самих источниках они мелкие.

use serde::Deserialize;
use serde_json::json;

use crate::{
    Error, Http, Result,
    http::{parse_json, text},
    is_public_url,
};

const API: &str = "https://shikimori.io/api/graphql";
const QUERY: &str = "query($name: String) { animes(search: $name, limit: 10) { \
                     name russian english synonyms airedOn { year } poster { originalUrl } } }";
const WHAT: &str = "ответ Shikimori";

/// Постер аниме с точно таким названием. `None` — такого нет или подходит несколько разных.
pub async fn poster(http: &Http, name: &str, year: Option<u16>) -> Result<Option<String>> {
    // Shikimori просит программы называть себя.
    let request = http.post(API).header("User-Agent", "AnimeBox");
    let answer = text(request.json(&json!({ "query": QUERY, "variables": { "name": name } }))).await?;
    choose(&answer, name, year)
}

#[derive(Deserialize)]
struct Answer {
    data: Option<Data>,
}

#[derive(Deserialize)]
struct Data {
    animes: Vec<Anime>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Anime {
    name: String,
    russian: Option<String>,
    english: Option<String>,
    #[serde(default)]
    synonyms: Vec<String>,
    aired_on: Option<Aired>,
    poster: Option<Poster>,
}

#[derive(Deserialize)]
struct Aired {
    year: Option<u16>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Poster {
    original_url: String,
}

impl Anime {
    fn is_called(&self, name: &str) -> bool {
        let names = [Some(&self.name), self.russian.as_ref(), self.english.as_ref()];
        names.into_iter().flatten().chain(&self.synonyms).any(|own| plain(own) == name)
    }
}

/// Чужой постер хуже мелкого, поэтому берём только однозначное совпадение.
fn choose(body: &str, name: &str, year: Option<u16>) -> Result<Option<String>> {
    let answer: Answer = parse_json(body, WHAT)?;
    let name = plain(name);
    if name.is_empty() {
        return Ok(None);
    }
    let mut found = answer.data.ok_or(Error::Parse(WHAT))?.animes;
    found.retain(|anime| anime.is_called(&name));
    if found.len() > 1 {
        found.retain(|anime| year.is_some() && anime.aired_on.as_ref().and_then(|aired| aired.year) == year);
    }
    let only = if found.len() == 1 { found.pop() } else { None };
    Ok(only.and_then(|anime| anime.poster).map(|poster| poster.original_url).filter(|url| is_public_url(url)))
}

/// Сайты по-разному ставят знаки, регистр и «ё».
fn plain(name: &str) -> String {
    let letters = name.chars().flat_map(char::to_lowercase).filter(|letter| letter.is_alphanumeric());
    letters.map(|letter| if letter == 'ё' { 'е' } else { letter }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_exact_name_gives_a_poster() {
        let body = include_str!("../tests/fixtures/shikimori_search.json");
        let poster = |name, year| choose(body, name, year).unwrap();
        let frieren = poster("Провожающая в последний путь Фрирен", None).unwrap();
        assert!(frieren.starts_with("https://"), "{frieren}");
        assert_eq!(poster("SOUSOU NO FRIEREN", None), Some(frieren));
        assert_eq!(poster("Фрирен", None), None);
        assert_eq!(poster("…", None), None);
        assert!(matches!(choose("{}", "Фрирен", None), Err(Error::Parse(_))));
    }

    #[test]
    fn a_remake_is_told_apart_by_year() {
        let anime = |year: u16| {
            json!({ "name": "Hunter x Hunter", "airedOn": { "year": year },
                    "poster": { "originalUrl": format!("https://img.example/{year}.jpg") } })
        };
        let body = json!({ "data": { "animes": [anime(1999), anime(2011)] } }).to_string();
        assert_eq!(choose(&body, "Hunter x Hunter", None).unwrap(), None);
        assert_eq!(
            choose(&body, "Hunter x Hunter", Some(2011)).unwrap().unwrap(),
            "https://img.example/2011.jpg"
        );
    }
}
