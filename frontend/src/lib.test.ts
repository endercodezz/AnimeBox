import { expect, test } from 'vitest'
import type { Hit, RoomView } from './api'
import { clock, episodes, isWaiting, mergeResults, nearest, newsOf, nextEpisode, placeOf, size, within } from './lib'

test('время, размер и числительные', () => {
  expect([clock(65), clock(3725), clock(NaN)]).toEqual(['1:05', '1:02:05', '0:00'])
  expect([size(71_000_000), size(2_140_000_000)]).toEqual(['71 МБ', '2,1 ГБ'])
  expect([1, 3, 11, 12, 21, 28].map(episodes)).toEqual(['1 серия', '3 серии', '11 серий', '12 серий', '21 серия', '28 серий'])
})

test('раздел для статуса в Discord', () => {
  expect(['/', '/library/a%3A1', '/downloads', '/title/a%3A1', '/watch/a%3A1/2'].map(placeOf)).toEqual(['home', 'library', 'downloads', null, null])
})

test('продолжаем с недосмотренной или следующей серии', () => {
  const list = [1, 2, 3].map((number) => ({ number, position: 0, duration: 0, watched: false }))
  expect(nextEpisode(list)?.number).toBe(1)
  list[1] = { number: 2, position: 300, duration: 1400, watched: false }
  expect(nextEpisode(list)?.number).toBe(2)
  list[1].position = 1390
  expect(nextEpisode(list)?.number).toBe(3)
  list[2] = { number: 3, position: 1400, duration: 1400, watched: true }
  expect(nextEpisode(list)?.number).toBe(3)
  // Отметка руками работает как просмотр, а пересмотр продолжается с места остановки.
  list[2] = { number: 3, position: 0, duration: 0, watched: false }
  list[1] = { number: 2, position: 0, duration: 0, watched: true }
  expect(nextEpisode(list)?.number).toBe(3)
  list[1].position = 100
  list[1].duration = 1400
  expect(nextEpisode(list)?.number).toBe(2)
  expect(nextEpisode([])).toBeUndefined()
})

test('одинаковые тайтлы объединяются, разные сезоны — нет', () => {
  const hit = (id: string, title: string, year: number | null): Hit => ({ id, key: id, title, year, original: null, poster: null, kind: null })
  const cards = mergeResults([
    { source: 'a', label: 'A', error: null, hits: [hit('a1', 'Кэйон!', 2009), hit('a2', 'Кэйон!!', 2010)] },
    { source: 'b', label: 'B', error: null, hits: [hit('b1', 'кэйон!', 2009), hit('b2', 'Кэйон!!', null)] },
  ])
  expect(cards.map((card) => card.sources.map((source) => source.id))).toEqual([['a1', 'b1'], ['a2', 'b2']])
})

test('новости лобби', () => {
  const media = { id: 'a:1', number: 2, voice: '', title: 'Врата' }
  const playback = { turn: 1, media, position: 100, at: 10, paused: false, waiting: false, speed: 1, by: 2 }
  const room: RoomView = { server: '', code: '', title: 'Лобби', me: 1, host: 2, members: [{ id: 1, name: 'Я' }, { id: 2, name: 'Аня' }], playback, online: true }
  const after = (change: Partial<RoomView['playback']>, members = room.members) => newsOf(room, { ...room, members, playback: { ...playback, ...change } }).map((line) => line.text)
  expect(newsOf(null, room)).toEqual([])
  expect(after({ position: 110, at: 20 })).toEqual([])
  expect(after({ turn: 2, position: 600, at: 20, waiting: true })).toEqual(['Аня: перемотка на 10:00'])
  expect(after({ turn: 2, position: 109, at: 20, waiting: true })).toEqual(['Аня: выравниваем время'])
  expect(after({ turn: 2, position: 600, at: 20, by: 1 })).toEqual([])
  expect(after({ paused: true, position: 110, at: 20 })).toEqual(['Аня: пауза'])
  expect(after({ turn: 2, media: { ...media, number: 3 } })).toEqual(['Аня: серия 3, Врата'])
  expect(after({}, [room.members[0], { id: 3, name: 'Миша' }])).toEqual(['Миша теперь в лобби', 'Аня больше не в лобби'])
})

test('капля остаётся в доке', () => {
  expect(within(560, 660, 6, 650)).toEqual([560, 650])
  expect(within(-3, 90, 6, 650)).toEqual([6, 90])
  expect([nearest([50, 150, 250], 99), nearest([50, 150, 250], 101), nearest([50, 150, 250], 900)]).toEqual([0, 1, 2])
})

test('неудавшуюся серию можно выбрать снова', () => {
  const states = ['queued', 'running', 'paused', 'done', 'failed'] as const
  expect(states.filter((state) => isWaiting({ state }))).toEqual(['queued', 'running', 'paused'])
})
