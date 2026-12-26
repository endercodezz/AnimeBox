//! Сайты с тайтлами. Разбор ответов — чистые функции без сети.

mod anilib;
mod aniliberty;
mod animego;
mod animevost;
mod dreamcast;
mod sameband;
mod yummy;

use scraper::{ElementRef, Selector};

use crate::{Episode, Hit, Http, Player, Result, Shelf, Source, Title};

pub async fn search(http: &Http, source: Source, query: &str) -> Result<Vec<Hit>> {
    match source {
        Source::AnimeGo => animego::search(http, query).await,
        Source::AniLiberty => aniliberty::search(http, query).await,
        Source::AnimeVost => animevost::search(http, query).await,
        Source::Yummy => yummy::search(http, query).await,
        Source::AniLib => anilib::search(http, query).await,
        Source::DreamCast => dreamcast::search(http, query).await,
        Source::SameBand => sameband::search(http, query).await,
    }
}

pub async fn shelves(http: &Http, source: Source) -> Result<Vec<Shelf>> {
    match source {
        Source::AnimeGo => animego::shelves(http).await,
        Source::AniLiberty => aniliberty::shelves(http).await,
        _ => Ok(Vec::new()),
    }
}

pub async fn title(http: &Http, source: Source, key: &str) -> Result<Title> {
    let mut title = match source {
        Source::AnimeGo => animego::title(http, key).await,
        Source::AniLiberty => aniliberty::title(http, key).await,
        Source::AnimeVost => animevost::title(http, key).await,
        Source::Yummy => yummy::title(http, key).await,
        Source::AniLib => anilib::title(http, key).await,
        Source::DreamCast => dreamcast::title(http, key).await,
        Source::SameBand => sameband::title(http, key).await,
    }?;
    title.episodes.sort_by(|a, b| a.number.total_cmp(&b.number));
    Ok(title)
}

pub async fn players(http: &Http, source: Source, episode: &Episode) -> Result<Vec<Player>> {
    match source {
        _ if !episode.players.is_empty() => Ok(episode.players.clone()),
        Source::AnimeGo => animego::players(http, &episode.key).await,
        Source::AniLib => anilib::players(http, &episode.key).await,
        _ => Ok(Vec::new()),
    }
}

fn select(css: &str) -> Selector {
    Selector::parse(css).expect("селектор задан в коде")
}

fn first<'a>(root: ElementRef<'a>, css: &str) -> Option<ElementRef<'a>> {
    root.select(&select(css)).next()
}

fn element_text(element: ElementRef) -> Option<String> {
    let text: String = element.text().collect();
    non_empty(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn attribute(root: ElementRef, css: &str, name: &str) -> Option<String> {
    first(root, css)?.attr(name).and_then(non_empty)
}

/// «12», «12.5», «12,5 серия» → число.
fn number(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    text[..end].trim_end_matches('.').parse().ok()
}

fn non_empty(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Описания приходят с тегами HTML.
fn plain_text(html: &str) -> String {
    let html = html.replace("<br />", "\n").replace("<br>", "\n").replace('\r', "");
    let text: String = scraper::Html::parse_fragment(&html).root_element().text().collect();
    let lines: Vec<_> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episode_numbers() {
        assert_eq!(number("12"), Some(12.0));
        assert_eq!(number("12.5"), Some(12.5));
        assert_eq!(number("12,5 серия"), Some(12.5));
        assert_eq!(number("7 серия"), Some(7.0));
        assert_eq!(number("Фильм"), None);
    }

    #[test]
    fn description_loses_tags() {
        assert_eq!(plain_text("Один &amp; два<br />\r\n<br />\r\n<b>три</b>"), "Один & два\nтри");
    }
}
