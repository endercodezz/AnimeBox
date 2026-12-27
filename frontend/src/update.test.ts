import { expect, test } from 'vitest'
import changelog from '../../CHANGELOG.md?raw'
import { releasesSince, updateNote } from './update'

test('причина сбоя обновления', () => {
  expect(updateNote({ kind: 'failed', reason: 'не хватает места на диске' }, true)).toBe('Не удалось обновить: не хватает места на диске')
  expect(updateNote({ kind: 'failed', reason: null }, true)).toContain('Проверьте сеть')
})

const text = `# История

## [3.2.0] — дата

Вступление.

### Окно

- Первое и
  [второе](https://example.org), \`код\`.
- **Третье**.
  [Подробнее](https://example.org).

## [3.1.1] — дата

- Починили.

## [3.1.0] — дата

- Старое.
`

test('«Что нового» после обновления', () => {
  const versions = (current: string, from: string | null) => releasesSince(text, current, from).map((item) => item.version)
  expect(versions('3.2.0', '3.1.0')).toEqual(['3.2.0', '3.1.1'])
  // Прошлая версия неизвестна — показываем только текущую.
  expect(versions('3.1.1', null)).toEqual(['3.1.1'])
  expect(versions('3.2.0', '3.0.0-beta.1')).toEqual(['3.2.0'])
  // Вернулись на старую версию или раздела для сборки нет.
  expect([versions('3.1.0', '3.2.0'), versions('4.0.0', '3.2.0')]).toEqual([[], []])
  expect(releasesSince(text.replaceAll('\n', '\r\n'), '3.2.0', null)[0].blocks).toEqual([
    { kind: 'text', text: 'Вступление.' },
    { kind: 'heading', text: 'Окно' },
    { kind: 'item', text: 'Первое и второе, код.' },
    { kind: 'item', text: 'Третье.' },
  ])
})

test('настоящая история изменений читается', () => {
  const [release] = releasesSince(changelog, '3.1.0', null)
  expect(release.blocks.length).toBeGreaterThan(5)
  expect(release.blocks.filter((block) => /[[\]*`#]|^- /.test(block.text))).toEqual([])
})
