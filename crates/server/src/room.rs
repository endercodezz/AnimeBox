//! Комната: кто в ней, что играет и чем её можно изменить. Про сеть здесь ничего нет.

use std::collections::{BTreeMap, BTreeSet};

use animebox_together::{FromMember, FromServer, Lobby, MAX_SEALED, Member, Playback};

/// Столько ждём, пока у всех откроется серия или закончится перемотка.
pub const WAIT: f64 = 20.0;
/// Пустую комнату бережём: связь могла пропасть на минуту.
pub const EMPTY: f64 = 120.0;

#[derive(Default)]
pub struct Room {
    title: String,
    members: BTreeMap<u32, Member>,
    /// Метка создателя.
    creator: String,
    host: Option<u32>,
    /// Кто сейчас смотрит, а не просто сидит в лобби.
    viewers: BTreeSet<u32>,
    /// Кого ещё ждём.
    awaited: BTreeSet<u32>,
    playback: Playback,
    waiting_since: f64,
    empty_since: Option<f64>,
}

impl Room {
    pub fn new(title: String, creator: String) -> Self {
        Self { title, creator, ..Self::default() }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// Строка для списка лобби.
    pub fn lobby(&self, code: &str) -> Lobby {
        Lobby {
            code: code.to_owned(),
            title: self.title.clone(),
            people: self.members.values().map(|member| member.name.clone()).collect(),
            media: self.playback.media.clone(),
        }
    }

    pub fn len(&self) -> usize {
        self.members.len()
    }

    pub fn members(&self) -> FromServer {
        FromServer::Members { host: self.host, members: self.members.values().cloned().collect() }
    }

    pub fn playback(&self) -> FromServer {
        FromServer::Playback(self.playback.clone())
    }

    pub fn enter(&mut self, member: Member, who: &str) {
        if self.host.is_none() || (!who.is_empty() && who == self.creator) {
            self.host = Some(member.id);
        }
        self.empty_since = None;
        self.members.insert(member.id, member);
    }

    /// Возвращает то, что нужно разослать.
    pub fn leave(&mut self, id: u32, now: f64) -> Vec<FromServer> {
        self.members.remove(&id);
        self.viewers.remove(&id);
        self.awaited.remove(&id);
        if self.host == Some(id) {
            self.host = self.members.keys().next().copied();
        }
        let mut news = vec![self.members()];
        if self.members.is_empty() {
            self.empty_since = Some(now);
            self.stand(now);
            self.playback.paused = true;
        } else if self.start_if_ready(now) {
            news.push(self.playback());
        }
        news
    }

    pub fn is_over(&self, now: f64) -> bool {
        self.empty_since.is_some_and(|since| now - since > EMPTY)
    }

    /// Кто-то так и не открыл серию: начинаем без него.
    pub fn tick(&mut self, now: f64) -> Option<FromServer> {
        (self.playback.waiting && now - self.waiting_since > WAIT).then(|| {
            self.start(now);
            self.playback()
        })
    }

    pub fn apply(&mut self, from: u32, message: FromMember, now: f64) -> Option<FromServer> {
        self.members.get(&from)?;
        match message {
            FromMember::Open { turn, media, position } => {
                // Когда серия кончается, следующую просят все сразу. Нужна только первая просьба.
                if turn != self.playback.turn || !is_sealed(&media) || !is_time(position) {
                    return None;
                }
                self.viewers.clear();
                self.awaited = self.members.keys().copied().collect();
                self.waiting_since = now;
                self.playback = Playback {
                    turn: turn + 1,
                    media: Some(media),
                    position,
                    at: now,
                    paused: false,
                    waiting: true,
                    speed: self.playback.speed,
                    by: Some(from),
                };
            }
            FromMember::Control { turn, position, paused, speed } => {
                let sane = is_time(position) && (0.25..=3.0).contains(&speed);
                if turn != self.playback.turn || self.playback.media.is_none() || !sane {
                    return None;
                }
                // Нажали «Смотреть», не дождавшись остальных, — значит, ждать не хотят.
                self.playback = Playback {
                    position,
                    at: now,
                    paused,
                    waiting: false,
                    speed,
                    by: Some(from),
                    ..self.playback.clone()
                };
            }
            FromMember::Seek { turn, position } => {
                if turn != self.playback.turn || self.playback.media.is_none() || !is_time(position) {
                    return None;
                }
                // Видео после перемотки у всех загружается разное время, поэтому потом начинаем вместе.
                // Если серия ещё не у всех открылась, ждём и тех, кто её открывает.
                if !self.playback.waiting {
                    self.awaited.clear();
                }
                self.awaited.extend(&self.viewers);
                self.waiting_since = now;
                self.playback = Playback {
                    turn: turn + 1,
                    position,
                    at: now,
                    waiting: !self.playback.paused && !self.awaited.is_empty(),
                    by: Some(from),
                    ..self.playback.clone()
                };
            }
            FromMember::Ready { turn } => {
                if turn != self.playback.turn {
                    return None;
                }
                self.viewers.insert(from);
                self.awaited.remove(&from);
                if !self.start_if_ready(now) {
                    return None;
                }
            }
            FromMember::Away => {
                self.viewers.remove(&from);
                return None;
            }
            FromMember::Say { text } => {
                return is_sealed(&text).then_some(FromServer::Chat { from, text });
            }
            FromMember::Look { .. } | FromMember::Join { .. } | FromMember::Ping { .. } => return None,
        }
        Some(self.playback())
    }

    fn start_if_ready(&mut self, now: f64) -> bool {
        let starts = self.playback.waiting && self.awaited.is_empty();
        if starts {
            self.start(now);
        }
        starts
    }

    fn start(&mut self, now: f64) {
        self.playback.waiting = false;
        self.playback.at = now;
    }

    fn stand(&mut self, now: f64) {
        self.playback.position = self.playback.position_at(now);
        self.playback.at = now;
        self.playback.waiting = false;
    }
}

/// Что внутри, сервер не знает и проверяет только размер.
pub fn is_sealed(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_SEALED && text.is_ascii()
}

fn is_time(seconds: f64) -> bool {
    (0.0..1_000_000.0).contains(&seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(people: u32) -> Room {
        let mut room = Room::default();
        for id in 1..=people {
            room.enter(Member { id, name: format!("Друг {id}") }, "");
        }
        room
    }

    fn open(room: &mut Room, from: u32, turn: u64, number: f64, now: f64) -> Option<FromServer> {
        let media = format!("sealed-{number}");
        room.apply(from, FromMember::Open { turn, media, position: 0.0 }, now)
    }

    #[test]
    fn episode_starts_when_everyone_is_ready() {
        let mut room = room(2);
        assert!(open(&mut room, 1, 0, 1.0, 10.0).is_some());
        assert!(room.playback.waiting);
        assert!(room.apply(1, FromMember::Ready { turn: 1 }, 12.0).is_none());
        assert!(room.apply(2, FromMember::Ready { turn: 1 }, 15.0).is_some());
        assert_eq!(room.playback.position_at(20.0), 5.0);
    }

    #[test]
    fn slow_friend_does_not_hold_everyone() {
        let mut room = room(3);
        open(&mut room, 1, 0, 1.0, 0.0);
        room.apply(1, FromMember::Ready { turn: 1 }, 1.0);
        assert!(room.tick(WAIT - 1.0).is_none());
        assert!(room.tick(WAIT + 1.0).is_some());
        assert!(room.tick(WAIT + 2.0).is_none());

        open(&mut room, 1, 1, 2.0, 30.0);
        room.apply(1, FromMember::Ready { turn: 2 }, 31.0);
        room.apply(2, FromMember::Ready { turn: 2 }, 31.0);
        assert_eq!(room.leave(3, 32.0).len(), 2, "ждали только того, кто вышел");
        assert!(!room.playback.waiting);
    }

    #[test]
    fn creator_stays_the_host() {
        let mut room = Room::new("Лобби".into(), "создатель".into());
        let member = |id| Member { id, name: "Друг".into() };
        room.enter(member(1), "создатель");
        room.enter(member(2), "друг");
        room.enter(member(3), "");
        assert_eq!(room.host, Some(1));
        room.leave(1, 1.0);
        assert_eq!(room.host, Some(2), "хост ушёл");
        room.enter(member(4), "создатель");
        assert_eq!(room.host, Some(4), "и вернулся");
        room.leave(2, 2.0);
        assert_eq!(room.host, Some(4));
    }

    #[test]
    fn everyone_waits_for_the_seek() {
        let mut room = room(3);
        open(&mut room, 1, 0, 1.0, 0.0);
        for id in 1..=3 {
            room.apply(id, FromMember::Ready { turn: 1 }, 1.0);
        }
        room.apply(3, FromMember::Away, 5.0);
        assert!(room.apply(2, FromMember::Seek { turn: 1, position: 600.0 }, 10.0).is_some());
        room.apply(2, FromMember::Ready { turn: 2 }, 11.0);
        assert_eq!(room.playback.position_at(11.5), 600.0, "первый ещё перематывает");
        assert!(
            room.apply(1, FromMember::Ready { turn: 2 }, 12.0).is_some(),
            "третий не смотрит, его не ждём"
        );
        assert_eq!(room.playback.position_at(13.0), 601.0);

        let pause = FromMember::Control { turn: 2, position: 601.0, paused: true, speed: 1.0 };
        room.apply(1, pause, 13.0);
        room.apply(1, FromMember::Seek { turn: 2, position: 30.0 }, 14.0);
        assert!(room.playback.paused && !room.playback.waiting, "на паузе ждать нечего");
    }

    #[test]
    fn seek_does_not_forget_those_who_still_open_the_episode() {
        let mut room = room(3);
        open(&mut room, 1, 0, 1.0, 0.0);
        room.apply(1, FromMember::Ready { turn: 1 }, 1.0);
        room.apply(1, FromMember::Seek { turn: 1, position: 90.0 }, 2.0);
        room.apply(1, FromMember::Ready { turn: 2 }, 3.0);
        assert!(room.playback.waiting, "двое ещё открывают серию");
        room.apply(2, FromMember::Ready { turn: 2 }, 4.0);
        assert!(room.apply(3, FromMember::Ready { turn: 2 }, 5.0).is_some());
        assert_eq!(room.playback.position_at(6.0), 91.0);
    }

    #[test]
    fn next_episode_is_opened_once() {
        let mut room = room(2);
        open(&mut room, 1, 0, 1.0, 0.0);
        assert!(open(&mut room, 1, 1, 2.0, 50.0).is_some());
        assert!(open(&mut room, 2, 1, 2.0, 50.1).is_none());
        assert_eq!(room.playback.turn, 2);
        let late = FromMember::Control { turn: 1, position: 5.0, paused: true, speed: 1.0 };
        assert!(room.apply(2, late, 50.2).is_none(), "команда для прошлой серии");
    }

    #[test]
    fn nonsense_changes_nothing() {
        let mut room = room(1);
        open(&mut room, 1, 0, 1.0, 0.0);
        for (position, speed) in [(-1.0, 1.0), (f64::NAN, 1.0), (1.0, 99.0), (1.0, f64::NAN)] {
            let message = FromMember::Control { turn: 1, position, paused: false, speed };
            assert!(room.apply(1, message, 1.0).is_none());
        }
        assert!(room.apply(9, FromMember::Say { text: "sealed".into() }, 1.0).is_none());
        assert!(room.apply(1, FromMember::Say { text: "s".repeat(MAX_SEALED + 1) }, 1.0).is_none());
    }

    #[test]
    fn empty_room_keeps_its_place_for_a_while() {
        let mut room = room(1);
        open(&mut room, 1, 0, 1.0, 0.0);
        room.apply(1, FromMember::Ready { turn: 1 }, 0.0);
        room.leave(1, 60.0);
        assert!(!room.is_over(60.0 + EMPTY));
        assert_eq!(room.playback.position_at(100.0), 60.0);
        room.enter(Member { id: 2, name: "Друг".into() }, "");
        assert!(!room.is_over(1000.0));
        room.leave(2, 1000.0);
        assert!(room.is_over(1001.0 + EMPTY));
    }
}
