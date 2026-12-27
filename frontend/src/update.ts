import { useEffect, useState } from 'react'
import { api, onUpdate, type UpdateState } from './api'

/** Версия программы и что с обновлением. `state: null` — эта сборка сама не обновляется. */
export function useUpdate(): { version: string; state: UpdateState | null } {
  const [version, setVersion] = useState('')
  const [state, setState] = useState<UpdateState | null>(null)
  useEffect(() => {
    let heard = false
    const stop = onUpdate((next) => {
      heard = true
      setState(next)
    })
    api.program().then(
      (program) => {
        setVersion(program.version)
        // Событие могло прийти раньше ответа, и оно свежее.
        if (!heard) setState(program.update)
      },
      () => {},
    )
    return stop
  }, [])
  return { version, state }
}

export function updateNote(state: UpdateState | null, automatic: boolean): string {
  switch (state?.kind) {
    case undefined:
      return 'Эта сборка сама не обновляется'
    case 'unknown':
      return 'Новую версию ещё не искали'
    case 'checking':
      return 'Ищем новую версию…'
    case 'latest':
      return 'Это последняя версия'
    case 'failed':
      return state.reason ? `Не удалось обновить: ${state.reason}` : 'Не удалось обновить. Проверьте сеть и попробуйте ещё раз'
    case 'available':
      return `Вышла версия ${state.version}`
    case 'loading':
      return `Скачиваем ${state.version}: ${state.percent}%`
    case 'ready':
      return automatic ? `Версия ${state.version} скачана и встанет, когда вы закроете программу` : `Версия ${state.version} скачана`
  }
}

export type Block = { kind: 'heading' | 'item' | 'text'; text: string }
export type Release = { version: string; blocks: Block[] }

/**
 * Разделы CHANGELOG.md для «Что нового»: от `current` до `from`, о которой человек уже читал.
 * Без `from` — только `current`. После возврата на старую версию рассказывать не о чем.
 */
export function releasesSince(changelog: string, current: string, from: string | null): Release[] {
  const releases = changelog.replaceAll('\r\n', '\n').split(/^## /m).slice(1).map(release)
  const start = releases.findIndex((item) => item.version === current)
  if (start < 0) return []
  const end = releases.findIndex((item) => item.version === from)
  return releases.slice(start, end < 0 ? start + 1 : end)
}

function release(section: string): Release {
  const [heading, ...lines] = section.split('\n')
  return { version: /^\[(.+?)\]/.exec(heading)?.[1] ?? '', blocks: blocksOf(lines) }
}

/** Заголовки, пункты и абзацы. Больше в наших файлах ничего нет, а строки таблиц разбирает `about.ts`. */
export function blocksOf(lines: string[]): Block[] {
  const blocks: Block[] = []
  let open = false
  for (const raw of lines) {
    const line = plain(raw.trim())
    const last = blocks.at(-1)
    if (!line) open = false
    else if (line.startsWith('### ')) blocks.push({ kind: 'heading', text: line.slice(4) })
    else if (line.startsWith('- ')) {
      blocks.push({ kind: 'item', text: line.slice(2) })
      open = true
    } else if (open && last) last.text += ` ${line}`
    else {
      blocks.push({ kind: 'text', text: line })
      open = true
    }
  }
  return blocks
}

/** Чужие сайты программа не открывает: ссылки становятся словами, а строка из одной ссылки не нужна. */
const plain = (line: string) => line.replace(/^\[[^\]]+\]\([^)]+\)\.?$/, '').replace(/\[(.+?)\]\(.+?\)/g, '$1').replace(/\*\*|`/g, '')
