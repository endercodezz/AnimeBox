import { useCallback, useEffect, useRef, useState } from 'react'
import { message, type Hit, type JobState, type List, type RoomView, type SourceResult } from './api'

const places = ['search', 'lists', 'together', 'library', 'downloads', 'settings'] as const

/** Раздел по адресу. На странице тайтла и в плеере — `null`: они рассказывают о себе сами. */
export function placeOf(pathname: string): 'home' | (typeof places)[number] | null {
  const name = pathname.split('/')[1]
  return name ? (places.find((place) => place === name) ?? null) : 'home'
}

export function clock(seconds: number): string {
  const total = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0))
  const [h, m, s] = [Math.floor(total / 3600), Math.floor(total / 60) % 60, total % 60]
  const pad = (value: number) => String(value).padStart(2, '0')
  return h ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`
}

export function size(bytes: number): string {
  if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(1).replace('.', ',')} ГБ`
  return `${Math.round(bytes / 1e6)} МБ`
}

/** Ошибки ядра начинаются со строчной буквы: они бывают и частью фразы. */
export function sentence(error: unknown): string {
  const text = message(error)
  return text.charAt(0).toUpperCase() + text.slice(1)
}

export function plural(count: number, one: string, few: string, many: string): string {
  const [last, tens] = [count % 10, count % 100]
  if (last === 1 && tens !== 11) return `${count} ${one}`
  return `${count} ${last >= 2 && last <= 4 && (tens < 12 || tens > 14) ? few : many}`
}

/** Есть ли в названии то, что набрали в поле отбора. */
export const matches = (title: string, filter: string) => {
  const clean = (text: string) => text.trim().toLowerCase().replaceAll('ё', 'е')
  return clean(title).includes(clean(filter))
}

export const episodes = (count: number) => plural(count, 'серия', 'серии', 'серий')

/** Серию досмотрели: титры до конца смотрят не все. */
export const watched = (position: number, duration: number) => duration > 0 && position / duration >= 0.9

type Progress = { position: number; duration: number; watched: boolean }

/** Просмотрена и не пересматривается сейчас. */
export const finished = (episode: Progress) => (episode.position > 0 ? watched(episode.position, episode.duration) : episode.watched)

/** С какой серии продолжать: недосмотренная последняя или следующая за ней. */
export function nextEpisode<T extends Progress>(list: T[]): T | undefined {
  const last = list.findLastIndex((episode) => episode.position > 0 || episode.watched)
  if (last < 0) return list[0]
  return finished(list[last]) ? (list[last + 1] ?? list[last]) : list[last]
}

export const listNames: Record<List, string> = {
  watching: 'Смотрю',
  planned: 'Буду смотреть',
  completed: 'Просмотрено',
  paused: 'Отложено',
  dropped: 'Брошено',
}

export type Card = Hit & { sources: { label: string; id: string }[] }

/** Один тайтл с разных сайтов — одна карточка. */
export function mergeResults(results: SourceResult[]): Card[] {
  const cards: Card[] = []
  const clean = (text: string) => text.toLowerCase().replaceAll('ё', 'е').replace(/[^\p{L}\p{N}!]/gu, '')
  const named = new Map<string, Card[]>()
  for (const { label, hits } of results) {
    for (const hit of hits) {
      const name = clean(hit.title)
      const namesakes = named.get(name) ?? []
      const same = namesakes.find(
        (card) =>
          (card.year === hit.year || !card.year || !hit.year) &&
          !card.sources.some((source) => source.label === label),
      )
      if (same) same.sources.push({ label, id: hit.id })
      else {
        const card = { ...hit, sources: [{ label, id: hit.id }] }
        cards.push(card)
        named.set(name, [...namesakes, card])
      }
    }
  }
  return cards
}

export type Loaded<T> = { data: T | null; error: string | null; reload: () => void }

/** Загружает данные и показывает только ответ на последний запрос. */
export function useLoad<T>(load: () => Promise<T>, key: unknown): Loaded<T> {
  const [state, setState] = useState<{ key: unknown; data: T | null; error: string | null }>({ key, data: null, error: null })
  const [turn, setTurn] = useState(0)
  const latest = useRef(load)
  latest.current = load
  useEffect(() => {
    let actual = true
    latest.current().then(
      (data) => actual && setState({ key, data, error: null }),
      (error) => actual && setState((old) => ({ key, data: old.key === key ? old.data : null, error: message(error) })),
    )
    return () => {
      actual = false
    }
  }, [key, turn])
  const reload = useCallback(() => setTurn((value) => value + 1), [])
  return state.key === key ? { ...state, reload } : { data: null, error: null, reload }
}

/** Строка чата. `from` — `null` у сообщений о том, что произошло в лобби. */
export type Line = { key: number; from: number | null; name: string; text: string }

type Media = RoomView['playback']['media']
export const sameMedia = (a: Media | undefined, b: Media | undefined) => a?.id === b?.id && a?.number === b?.number && a?.voice === b?.voice

/** Что изменилось в лобби, словами. Свои действия не описываем. */
export function newsOf(old: RoomView | null, view: RoomView): Omit<Line, 'key'>[] {
  if (!old) return []
  const news: string[] = []
  const name = (id: number | null) => view.members.find((member) => member.id === id)?.name
  for (const member of view.members) if (member.id !== view.me && !old.members.some(({ id }) => id === member.id)) news.push(`${member.name} теперь в лобби`)
  for (const member of old.members) if (member.id !== old.me && !view.members.some(({ id }) => id === member.id)) news.push(`${member.name} больше не в лобби`)
  const [before, now] = [old.playback, view.playback]
  const who = name(now.by)
  if (who && now.by !== view.me && view.online && old.online) {
    if (!sameMedia(now.media, before.media)) {
      if (now.media) news.push(`${who}: серия ${now.media.number}, ${now.media.title}`)
    } else if (now.turn !== before.turn) {
      const expected = before.position + (before.paused || before.waiting ? 0 : (now.at - before.at) * before.speed)
      // Обычная перемотка дальше: самый короткий шаг — 5 секунд.
      news.push(`${who}: ${Math.abs(expected - now.position) < 3 ? 'выравниваем время' : `перемотка на ${clock(now.position)}`}`)
    } else if (now.speed !== before.speed) news.push(`${who}: скорость ${String(now.speed).replace('.', ',')}×`)
    else if (now.paused !== before.paused) news.push(`${who}: ${now.paused ? 'пауза' : 'продолжаем'}`)
  }
  return news.map((text) => ({ from: null, name: '', text }))
}

/** Не выпускает каплю за стенки: по инерции она проскакивает чуть дальше цели. */
export const within = (left: number, right: number, start: number, end: number): [number, number] => [Math.max(start, left), Math.min(end, right)]

/** Номер ближайшей к `at` точки. */
export const nearest = (points: number[], at: number): number =>
  points.reduce((best, point, index) => (Math.abs(point - at) < Math.abs(points[best] - at) ? index : best), 0)

/** Серия ещё в загрузках. Неудавшуюся можно поставить снова, например с другой озвучкой. */
export const isWaiting = ({ state }: { state: JobState }) => state !== 'done' && state !== 'failed'
