use std::collections::HashMap;

use scraper::{ElementRef, Html};
use serde::Deserialize;

use super::{attribute, element_text, first, non_empty, number, plain_text, select};
use crate::{
    Episode, Error, Hit, Http, Link, Player, Result, Shelf, ShelfItem, Title,
    http::{absolute, json, parse_json, text},
    players::host_label,
};

const BASE: &str = "https://animego.me";

pub async fn search(http: &Http, query: &str) -> Result<Vec<Hit>> {
    let page = text(http.get(&format!("{BASE}/search/anime")).query(&[("q", query)])).await?;
    parse_search(&page)
}

pub async fn shelves(http: &Http) -> Result<Vec<Shelf>> {
    Ok(vec![parse_home(&text(http.get(&format!("{BASE}/"))).await?)?])
}

pub async fn title(http: &Http, key: &str) -> Result<Title> {
    let id = key.rsplit('-').next().filter(|id| id.bytes().all(|b| b.is_ascii_digit()));
    let id = id.ok_or(Error::NotFound)?;
    if !key.starts_with("/anime/") {
        return Err(Error::NotFound);
    }
    let player_url = format!("{BASE}/player/{id}");
    let (page, player) = tokio::join!(text(http.get(&format!("{BASE}{key}"))), content(http, &player_url));
    let mut title = parse_title(&page?)?;
    title.episodes = parse_episodes(&player?)?;
    Ok(title)
}

pub async fn players(http: &Http, episode: &str) -> Result<Vec<Player>> {
    parse_players(&content(http, &format!("{BASE}/player/videos/{episode}")).await?)
}

#[derive(Deserialize)]
struct Envelope {
    data: Content,
}

#[derive(Deserialize)]
struct Content {
    content: String,
}

async fn content(http: &Http, url: &str) -> Result<String> {
    let request = http.get(url).header("X-Requested-With", "XMLHttpRequest");
    Ok(json::<Envelope>(request, "плеер AnimeGO").await?.data.content)
}

fn parse_search(page: &str) -> Result<Vec<Hit>> {
    let html = Html::parse_document(page);
    if !page.contains("ani-list") && !page.contains("animego") {
        return Err(Error::Parse("поиск AnimeGO"));
    }
    let mut hits = Vec::new();
    for item in html.select(&select(".ani-list .ani-grid__item")) {
        let link = first(item, ".ani-grid__item-title a").ok_or(Error::Parse("поиск AnimeGO"))?;
        let details: Vec<_> =
            item.select(&select(".ani-grid__item-genres__link")).filter_map(element_text).collect();
        hits.push(Hit {
            key: link.attr("href").ok_or(Error::Parse("поиск AnimeGO"))?.replace(BASE, ""),
            title: element_text(link).ok_or(Error::Parse("поиск AnimeGO"))?,
            original: first(item, ".ani-grid__item-body > .fw-lighter").and_then(element_text),
            poster: poster(item),
            year: details.iter().find_map(|text| text.parse().ok()),
            kind: details.into_iter().find(|text| text.parse::<u16>().is_err()),
        });
    }
    Ok(hits)
}

/// Исходный постер: уменьшенный мутный, а исходный и сам невелик.
fn poster(item: ElementRef<'_>) -> Option<String> {
    attribute(item, ".image__img", "src").map(|url| url.replace("/v/250x350/", "/"))
}

/// Верхняя карусель главной страницы. Сезон в её названии сайт меняет сам.
fn parse_home(page: &str) -> Result<Shelf> {
    let html = Html::parse_document(page);
    let mut items = Vec::new();
    for item in html.select(&select(".scroll-snap-slider__homepage .ani-grid__item")) {
        let link = first(item, ".ani-grid__item-title a").ok_or(Error::Parse("главная AnimeGO"))?;
        let hit = Hit {
            key: link.attr("href").ok_or(Error::Parse("главная AnimeGO"))?.replace(BASE, ""),
            title: element_text(link).ok_or(Error::Parse("главная AnimeGO"))?,
            original: first(item, ".ani-grid__item-body > .fw-lighter").and_then(element_text),
            poster: poster(item),
            year: None,
            kind: None,
        };
        items.push(ShelfItem { hit, episode: None, description: None });
    }
    if items.is_empty() {
        return Err(Error::Parse("главная AnimeGO"));
    }
    let name = first(html.root_element(), ".homepage-header__link").and_then(element_text);
    Ok(Shelf { name: name.unwrap_or_else(|| "Новый сезон".into()), items })
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Metadata {
    alternate_name: Option<String>,
    description: Option<String>,
    genre: Vec<String>,
    date_published: Option<String>,
}

fn parse_title(page: &str) -> Result<Title> {
    let html = Html::parse_document(page);
    let root = html.root_element();
    // Дополнительные сведения: без них страница всё равно открывается.
    let metadata: Metadata = first(root, r#"script[type="application/ld+json"]"#)
        .and_then(|script| parse_json(&script.text().collect::<String>(), "сведения AnimeGO").ok())
        .unwrap_or_default();
    let description = first(root, ".description")
        .map(|element| plain_text(&element.inner_html()))
        .filter(|text| !text.is_empty())
        .or(metadata.description)
        .unwrap_or_default();
    Ok(Title {
        title: first(root, ".entity__title h1")
            .and_then(element_text)
            .ok_or(Error::Parse("название AnimeGO"))?,
        original: metadata.alternate_name,
        poster: attribute(root, ".entity__poster img.image__img", "src"),
        year: metadata.date_published.and_then(|date| date.get(..4)?.parse().ok()),
        description,
        genres: metadata.genre,
        episodes: Vec::new(),
    })
}

fn parse_episodes(content: &str) -> Result<Vec<Episode>> {
    let html = Html::parse_fragment(content);
    let mut episodes = Vec::new();
    for item in html.select(&select(".player-video-bar__item[data-episode]")) {
        let label = item.attr("data-episode-number").unwrap_or_default();
        episodes.push(Episode {
            number: number(label).unwrap_or(episodes.len() as f64 + 1.0),
            name: item.attr("data-episode-title").and_then(non_empty),
            key: item.attr("data-episode").unwrap_or_default().to_owned(),
            players: Vec::new(),
        });
    }
    if episodes.is_empty() {
        // У фильмов списка серий нет: плееры лежат сразу на странице.
        let players = parse_players(content)?;
        if !players.is_empty() {
            episodes.push(Episode { number: 1.0, name: None, key: String::new(), players });
        }
    }
    Ok(episodes)
}

fn parse_players(content: &str) -> Result<Vec<Player>> {
    let html = Html::parse_fragment(content);
    let voices: HashMap<_, _> = html
        .select(&select("button[data-translation]"))
        .filter_map(|button| {
            Some((button.attr("data-translation")?.trim(), first(button, "span").and_then(element_text)?))
        })
        .collect();
    html.select(&select("button[data-player]"))
        .map(|button| {
            let url = absolute(button.attr("data-player").unwrap_or_default());
            let voice = button
                .attr("data-ptranslation")
                .and_then(|id| voices.get(id.trim()).cloned())
                .or_else(|| button.attr("data-translation-title").and_then(non_empty))
                .ok_or(Error::Parse("озвучка AnimeGO"))?;
            Ok(Player { voice, host: host_label(&url), link: Link::Embed(url), opening: None, ending: None })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_page() {
        let Shelf { name, items } =
            parse_home(include_str!("../../tests/fixtures/animego_home.html")).unwrap();
        assert_eq!(name, "Аниме зимнего сезона");
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0].hit.key,
            "/anime/magiya-i-muskuly-turnir-trekh-magii-final-nyi-yekzamen-na-zvaniye-vestnika-boga-4450"
        );
        assert!(items[0].hit.poster.as_ref().unwrap().starts_with("https://img.animego.me/anime/"));
        assert!(parse_home("<html></html>").is_err());
    }

    #[test]
    fn search_page() {
        let hits = parse_search(include_str!("../../tests/fixtures/animego_search.html")).unwrap();
        assert_eq!(hits[0].key, "/anime/keyon-2512");
        assert_eq!(hits[0].title, "Кэйон!");
        assert_eq!(hits[0].original.as_deref(), Some("K-On!"));
        assert_eq!(hits[0].year, Some(2009));
        assert_eq!(hits[0].kind.as_deref(), Some("Сериал"));
        assert!(hits[0].poster.as_deref().unwrap().starts_with("https://img.animego.me/"));
        assert_eq!(hits[1].key, "/anime/keyon-2514");
    }

    #[test]
    fn foreign_page_is_an_error() {
        assert!(matches!(parse_search("<html>Проверка браузера</html>"), Err(Error::Parse(_))));
        assert!(matches!(parse_title("<html></html>"), Err(Error::Parse(_))));
    }

    #[test]
    fn title_page() {
        let title = parse_title(include_str!("../../tests/fixtures/animego_title.html")).unwrap();
        assert_eq!(title.title, "Кэйон!");
        assert_eq!(title.year, Some(2009));
        assert!(title.description.contains("школьных клубов"));
        assert!(title.poster.is_some());
        assert!(!title.genres.is_empty());
    }

    #[test]
    fn episodes_and_players() {
        let episodes =
            parse_episodes(&fixture(include_str!("../../tests/fixtures/animego_player.json"))).unwrap();
        assert_eq!(episodes.len(), 13);
        assert_eq!((episodes[0].number, episodes[0].key.as_str()), (1.0, "32827"));

        let players =
            parse_players(&fixture(include_str!("../../tests/fixtures/animego_videos.json"))).unwrap();
        assert_eq!(players.len(), 4);
        assert_eq!(players[0].voice, "AniDUB");
        assert_eq!(players[0].host, "aniboom");
        assert_eq!(players[1].host, "kodik");
        assert!(
            matches!(&players[1].link, Link::Embed(url) if url.starts_with("https://kodikplayer.com/seria/"))
        );
    }

    #[test]
    fn film_has_one_episode_with_players() {
        let content = r#"<button data-translation="2"><span>AniLibria</span></button>
            <button data-player="//aniboom.one/embed/x?a=1&amp;b=2" data-ptranslation="2"><span>AniBoom</span></button>"#;
        let episodes = parse_episodes(content).unwrap();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].players[0].voice, "AniLibria");
        assert_eq!(episodes[0].players[0].link, Link::Embed("https://aniboom.one/embed/x?a=1&b=2".into()));
    }

    fn fixture(json: &str) -> String {
        parse_json::<Envelope>(json, "фикстура").unwrap().data.content
    }
}
