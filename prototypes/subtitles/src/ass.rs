//! Из файла `.ass` нужно только время реплик.

/// Начало и конец реплики в секундах.
pub type Line = (f64, f64);

pub fn dialogue(text: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = text.lines().filter_map(line).collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines.dedup();
    lines
}

fn line(line: &str) -> Option<Line> {
    // Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
    let fields: Vec<_> = line.strip_prefix("Dialogue:")?.splitn(10, ',').collect();
    let [_, start, end, style, _, _, _, _, _, text] = fields[..] else { return None };
    // Надписи и песни к речи отношения не имеют.
    let style = style.to_lowercase();
    let song =
        ["op", "ed"].iter().any(|name| style.split(|c: char| !c.is_alphabetic()).any(|part| part == *name));
    let sign = ["sign", "надпис", "title", "song", "karaoke", "opening", "ending", "caption"]
        .iter()
        .any(|name| style.contains(name));
    let placed = ["\\pos", "\\move", "\\p1", "\\k", "\\an8"].iter().any(|tag| text.contains(tag));
    let (start, end) = (seconds(start)?, seconds(end)?);
    (!song && !sign && !placed && end > start && end - start < 15.0).then_some((start, end))
}

fn seconds(time: &str) -> Option<f64> {
    let mut total = 0.0;
    for part in time.trim().split(':') {
        total = total * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_speech() {
        let text = "[Events]\n\
            Dialogue: 0,0:00:01.50,0:00:03.00,Default,,0,0,0,,Привет, мир\n\
            Dialogue: 0,0:01:00.00,0:01:02.00,Sign,,0,0,0,,Школа\n\
            Dialogue: 0,0:01:00.00,0:01:02.00,OP - Romaji,,0,0,0,,ля\n\
            Dialogue: 0,0:01:05.00,0:01:06.00,Default,,0,0,0,,{\\pos(1,2)}Вывеска\n\
            Comment: 0,0:01:05.00,0:01:06.00,Default,,0,0,0,,нет\n";
        assert_eq!(dialogue(text), [(1.5, 3.0)]);
    }
}
