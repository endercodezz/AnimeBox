import { expect, test } from 'vitest'
import { firstStep } from './sharp'

test('картинку сначала приводим к размеру, который делится пополам до нужного', () => {
  expect([0.5, 1, 1.4, 2, 3.26, 4].map(firstStep)).toEqual([1, 1, 2, 2, 4, 4])
})
