import { expect, test } from 'vitest'
import { licenses, projectsOf } from './about'

test('стороннее ПО', () => {
  const text = `# Стороннее ПО

Вступление.

## anicli-api

- **Автор:** vypivshiy
- **Лицензия:** MIT, текст — в
  [файле](crates/anicli/LICENSE), рядом

## Окно

| Проект | Лицензия | Для чего |
|---|---|---|
| [Tauri](https://tauri.app) и плагины | MIT | Окно |

Полный список: \`cargo metadata\`.
`
  expect(projectsOf(text)).toEqual([
    {
      name: 'anicli-api',
      blocks: [
        { kind: 'item', text: 'Автор: vypivshiy' },
        { kind: 'item', text: 'Лицензия: MIT, текст — в файле, рядом' },
      ],
    },
    {
      name: 'Окно',
      blocks: [
        { kind: 'item', text: 'Tauri и плагины: MIT. Окно' },
        { kind: 'text', text: 'Полный список: cargo metadata.' },
      ],
    },
  ])
})

test('лицензии внутри программы', async () => {
  const { own, anicli, projects } = await licenses()
  expect(own).toContain('enderlit')
  expect(anicli).toContain('vypivshiy')
  expect(projects.map(({ name }) => name)).toEqual(expect.arrayContaining(['anicli-api', 'libmpv', 'FFmpeg']))
  expect(projects.flatMap(({ blocks }) => blocks).some(({ text }) => /\||\]\(/.test(text))).toBe(false)
})
