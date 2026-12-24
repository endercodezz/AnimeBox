import { expect, test } from 'vitest'
import type { Hit } from './api'
import { clock, episodes, mergeResults, nextEpisode, size } from './lib'

test('время, размер и числительные', () => {
  expect([clock(65), clock(3725), clock(NaN)]).toEqual(['1:05', '1:02:05', '0:00'])
  expect([size(71_000_000), size(2_140_000_000)]).toEqual(['71 МБ', '2,1 ГБ'])
  expect([1, 3, 11, 12, 21, 28].map(episodes)).toEqual(['1 серия', '3 серии', '11 серий', '12 серий', '21 серия', '28 серий'])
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
