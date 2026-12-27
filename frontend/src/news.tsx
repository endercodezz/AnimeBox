import { useEffect, useRef, useState } from 'react'
import { useLocation } from 'react-router-dom'
import { api, message } from './api'
import { Button, useToast } from './ui'
import { releasesSince, updateNote, useUpdate, type Block, type Release } from './update'

/** Версии, для которых нажали «Позже». До следующего запуска о них не напоминаем. */
const postponed = new Set<string>()

/** «Вышла новая версия». В плеере молчит: он не внутри `Shell`. */
export function NewVersion() {
  const { state } = useUpdate()
  const { pathname } = useLocation()
  const toast = useToast()
  const [version, setVersion] = useState('')
  const [automatic, setAutomatic] = useState(true)
  const [, redraw] = useState(0)
  const next = state && 'version' in state ? state.version : ''
  // При проверке и сбое номера в состоянии нет, а карточка уже на экране.
  if (next && next !== version) setVersion(next)
  useEffect(() => {
    if (next) api.settings().then((settings) => setAutomatic(settings.auto_update), () => {})
  }, [next, state?.kind, pathname])

  // В настройках то же самое написано и без карточки.
  if (!state || state.kind === 'latest' || !version || postponed.has(version) || pathname === '/settings') return null
  const run = (action: () => Promise<void>) => () => void action().catch((error) => toast(message(error)))
  const download = run(() => api.checkUpdate(true))
  return (
    <aside className="new-version" aria-label="Новая версия">
      <h2>Вышла новая версия</h2>
      <p className="muted" role="status">
        {state.kind === 'available' ? `AnimeBox ${version} можно скачать` : updateNote(state, automatic)}
      </p>
      <div className="row">
        {state.kind === 'available' && <Button main onClick={download}>Обновить</Button>}
        {state.kind === 'failed' && <Button main onClick={download}>Ещё раз</Button>}
        {state.kind === 'ready' && <Button main onClick={run(api.restartToUpdate)}>Перезапустить</Button>}
        <Button
          onClick={() => {
            postponed.add(version)
            redraw((count) => count + 1)
          }}
        >
          Позже
        </Button>
      </div>
    </aside>
  )
}

/** Новости версии `version`, а с `from` — и всех, что вышли после неё. */
export async function notesOf(version: string, from: string | null = null): Promise<Release[]> {
  const { default: changelog } = await import('../../CHANGELOG.md?raw')
  return releasesSince(changelog, version, from)
}

export const Notes = ({ releases }: { releases: Release[] }) =>
  releases.map(({ version, blocks }) => (
    <section key={version}>
      <p className="muted">AnimeBox {version}</p>
      <Blocks blocks={blocks} />
    </section>
  ))

export const Blocks = ({ blocks }: { blocks: Block[] }) =>
  blocks.map(({ kind, text }, index) =>
    kind === 'heading' ? <h3 key={index}>{text}</h3> : <p key={index} data-item={kind === 'item'}>{text}</p>,
  )

async function unread(): Promise<Release[]> {
  const updated = await api.updated()
  if (!updated) return []
  const { version } = await api.program()
  const releases = await notesOf(version, updated.from)
  if (!releases.length) await api.newsSeen()
  return releases
}

/** «Что нового» после обновления. Пока окно не закрыли, оно появится и при следующем запуске. */
export function WhatsNew() {
  const [releases, setReleases] = useState<Release[]>([])
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    let left = false
    unread().then((found) => !left && setReleases(found), () => {})
    return () => {
      left = true
    }
  }, [])
  useEffect(() => {
    if (releases.length && !dialog.current?.open) dialog.current?.showModal()
  }, [releases])
  if (!releases.length) return null
  const close = () => {
    setReleases([])
    api.newsSeen().catch(() => {})
  }
  return (
    <dialog ref={dialog} className="news" aria-labelledby="news-title" onClose={close}>
      <h1 id="news-title">Что нового</h1>
      {/* Окно отдаёт фокус тексту: его сразу можно листать стрелками. */}
      <div className="news-text notes" tabIndex={0}>
        <Notes releases={releases} />
      </div>
      <Button main onClick={() => dialog.current?.close()}>
        Понятно
      </Button>
    </dialog>
  )
}
