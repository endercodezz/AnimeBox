import { useState, useSyncExternalStore, type ReactNode } from 'react'
import icon from '../../../apps/desktop/icons/icon.png'
import { licenses } from '../about'
import { api, message, type Checked, type Imported, type Settings } from '../api'
import { episodes, useLoad } from '../lib'
import { Blocks, Notes, notesOf } from '../news'
import { savedTheme, setGlass, setTheme, solidDock } from '../theme'
import { updateNote, useUpdate } from '../update'
import { Button, Dialog, Failure, Icon, Line, Select, Spinner, Tabs, Top, useToast, type IconName } from '../ui'

/** Отвечает тем, что сохранилось. */
type Save = (change: Partial<Settings>) => Promise<Settings | undefined>

const heights = (list: number[]) => list.map((value) => ({ value, name: `${value}p` }))

/** Перенесённое из 2.0 значение может не входить в список. */
const options = (usual: number[], current: number) => (usual.includes(current) ? usual : [...usual, current])

function verdict(checked: Checked | 'busy' | undefined): string | undefined {
  if (!checked) return undefined
  if (checked === 'busy') return 'Проверяем…'
  if (checked.kind === 'works') return `Работает, видео ${checked.quality}p`
  if (checked.kind === 'searchOnly') return 'Поиск работает. Проверочного аниме на сайте нет, видео не проверено'
  return `Сбой на этапе «${checked.stage}»: ${checked.error}`
}

/** Группа настроек. Все они на одном экране: искать нужную по вкладкам не приходится. */
const Group = ({ icon, title, aside, children }: { icon: IconName; title: string; aside?: ReactNode; children: ReactNode }) => (
  <section className="panel group">
    <div className="group-top">
      <Icon name={icon} size={22} />
      <h2>{title}</h2>
      {aside}
    </div>
    {children}
  </section>
)

const Toggle = ({ title, note, on, change }: { title: string; note?: string; on: boolean; change: (on: boolean) => void }) => (
  <Line title={title} note={note}>
    <input type="checkbox" checked={on} onChange={(e) => change(e.target.checked)} />
  </Line>
)

function Watching({ saved, save }: { saved: Settings; save: Save }) {
  return (
    <Group icon="play" title="Просмотр">
      <Line title="Качество" note="Если такого нет, возьмём ближайшее ниже">
        <Select label="Качество" value={saved.quality} onChange={(quality) => save({ quality })} options={heights([2160, 1440, 1080, 720, 480, 360])} />
      </Line>
      <Line title="В новом аниме включать">
        <Tabs
          label="В новом аниме включать"
          value={saved.subtitles_first ? 'subtitles' : 'voice'}
          onChange={(value) => save({ subtitles_first: value === 'subtitles' })}
          options={[
            { value: 'voice', name: 'Озвучку' },
            { value: 'subtitles', name: 'Субтитры' },
          ]}
        />
      </Line>
      <Toggle title="Включать следующую серию" on={saved.autoplay} change={(autoplay) => save({ autoplay })} />
    </Group>
  )
}

function Downloading({ saved, save }: { saved: Settings; save: Save }) {
  const toast = useToast()
  const pick = () => api.pickFolder().then((library) => (library ? save({ library }) : undefined), (error) => toast(message(error)))
  return (
    <Group icon="download" title="Загрузки">
      <Line title="Папка" note={saved.library}>
        <Button onClick={pick}>Выбрать</Button>
      </Line>
      <Line title="Серий одновременно">
        <Select label="Серий одновременно" value={saved.parallel} onChange={(parallel) => save({ parallel })} options={[1, 2, 3, 4, 5, 6].map((value) => ({ value, name: String(value) }))} />
      </Line>
      <Toggle title="Сжимать для Steam Deck" note="Файлы станут меньше, но сжатие может идти дольше, чем загрузка" on={saved.compress} change={(compress) => save({ compress })} />
      {saved.compress && (
        <>
          <Line title="Высота кадра" note="У экрана Steam Deck — 800 точек">
            <Select label="Высота кадра" value={saved.compress_height} onChange={(compress_height) => save({ compress_height })} options={heights(options([1080, 720, 480], saved.compress_height))} />
          </Line>
          <Line title="Картинка">
            <Select
              label="Картинка"
              value={saved.compress_crf}
              onChange={(compress_crf) => save({ compress_crf })}
              options={options([20, 23, 28], saved.compress_crf).map((value) => ({ value, name: { 20: 'Лучше', 23: 'Обычная', 28: 'Файл меньше' }[value] ?? `CRF ${value}` }))}
            />
          </Line>
        </>
      )}
    </Group>
  )
}

function Sources({ saved, save }: { saved: Settings; save: Save }) {
  const { data } = useLoad(api.sources, 'sources')
  const [results, setResults] = useState<Record<string, Checked | 'busy'>>({})
  const [proxy, setProxy] = useState(saved.proxy ?? '')
  const { disabled } = saved
  const busy = Object.values(results).includes('busy')
  const on = data?.filter((source) => !disabled.includes(source.id)) ?? []

  function check() {
    for (const { id } of on) {
      setResults((old) => ({ ...old, [id]: 'busy' }))
      api
        .checkSource(id)
        .catch((error): Checked => ({ kind: 'broken', stage: 'проверка', error: message(error) }))
        .then((checked) => setResults((old) => ({ ...old, [id]: checked })))
    }
  }

  return (
    <Group
      icon="globe"
      title="Источники"
      aside={
        <Button disabled={busy || !on.length} onClick={check}>
          {busy ? 'Проверяем…' : 'Проверить'}
        </Button>
      }
    >
      {data?.map(({ id, label }) => (
        <Toggle
          key={id}
          title={label}
          note={verdict(results[id]) ?? (id === 'anilib' ? 'Сайт не пускает сторонние программы' : undefined)}
          on={!disabled.includes(id)}
          change={(on) => save({ disabled: on ? disabled.filter((item) => item !== id) : [...disabled, id] })}
        />
      ))}
      <Line title="Прокси" note="http:// или socks5://. Видео через socks5 не пойдёт">
        <input value={proxy} placeholder="Не используется" spellCheck={false} onChange={(e) => setProxy(e.target.value)} onBlur={() => save({ proxy: proxy.trim() || null })} />
      </Line>
    </Group>
  )
}

/** То, что человек вставляет агенту: понятно и ему, и терминалу Claude Code. */
const invitation = (address: string, key: string) =>
  `Подключи MCP-сервер программы AnimeBox. Адрес (HTTP): ${address}, заголовок Authorization: Bearer ${key}
Для Claude Code: claude mcp add --transport http --scope user animebox ${address} --header "Authorization: Bearer ${key}"`

function Agent({ saved, save }: { saved: Settings; save: Save }) {
  const toast = useToast()
  const { data } = useLoad(api.agentStatus, `agent ${saved.mcp}`)
  // Подключение, которое не дала скопировать система.
  const [text, setText] = useState('')
  async function turn(mcp: boolean) {
    const now = await save({ mcp })
    if (!now?.mcp) return
    const { address, error } = await api.agentStatus()
    if (error) return
    const text = invitation(address, now.mcp_key)
    // На macOS и Linux буфер открыт только в самый миг щелчка, а ключ приходит позже.
    try {
      await navigator.clipboard.writeText(text)
      toast('Подключение скопировано. Вставьте его агенту')
    } catch {
      setText(text)
    }
  }
  return (
    <>
      <Toggle
        title="Управление из ИИ-агента"
        note={saved.mcp && data?.error ? `Не включилось: ${data.error}` : 'Агент сможет всё, что и вы, и увидит ваши списки и историю. При включении скопируем подключение, его нужно вставить агенту'}
        on={saved.mcp}
        change={(on) => void turn(on).catch((error) => toast(message(error)))}
      />
      {text && (
        <Dialog title="Подключение для агента" close={() => setText('')}>
          <p>Скопируйте этот текст и вставьте его агенту.</p>
          <pre className="report">{text}</pre>
        </Dialog>
      )}
    </>
  )
}

function Appearance({ saved, save }: { saved: Settings; save: Save }) {
  const { data: discord } = useLoad(api.discordAvailable, 'discord')
  const [theme, choose] = useState(savedTheme)
  const [solid, setSolid] = useState(solidDock)
  return (
    <Group icon="settings" title="Приложение">
      <Line title="Тема" note="Плеер всегда тёмный">
        <Select
          label="Тема"
          value={theme}
          onChange={(value) => {
            choose(value)
            setTheme(value)
          }}
          options={[
            { value: 'system', name: 'Как в системе' },
            { value: 'light', name: 'Светлая' },
            { value: 'dark', name: 'Тёмная' },
          ]}
        />
      </Line>
      <Toggle
        title="Стеклянная панель внизу"
        note="Со сплошной легче видеокарте и батарее"
        on={!solid}
        change={(glass) => {
          setSolid(!glass)
          setGlass(glass)
        }}
      />
      <Agent saved={saved} save={save} />
      {discord && (
        <Toggle title="Статус в Discord" note="Друзья видят, что вы смотрите. Discord должен быть запущен" on={saved.discord} change={(discord) => save({ discord })} />
      )}
      {discord && saved.discord && <Toggle title="Скрывать название в статусе" on={saved.discord_hide} change={(discord_hide) => save({ discord_hide })} />}
    </Group>
  )
}

type Window = 'news' | 'report' | 'licenses' | 'import'

function About({ saved, save, imported }: { saved: Settings; save: Save; imported: () => void }) {
  const { version, state } = useUpdate()
  const [open, setOpen] = useState<Window | null>(null)
  const toast = useToast()
  const run = (action: () => Promise<void>) => () => void action().catch((error) => toast(message(error)))
  const close = () => setOpen(null)
  const rows: { window: Window; icon: IconName; name: string }[] = [
    { window: 'news', icon: 'star', name: 'Что нового' },
    { window: 'report', icon: 'chat', name: 'Сообщить об ошибке' },
    { window: 'import', icon: 'swap', name: 'Перенести из старой версии' },
    { window: 'licenses', icon: 'file', name: 'Лицензии' },
  ]
  return (
    <section className="panel group about">
      <div className="about-top">
        <img src={icon} alt="" width={84} height={84} />
        <div>
          <h2>AnimeBox {version}</h2>
          <p className="muted">
            Автор —{' '}
            <button type="button" className="link" onClick={run(() => api.openPage('author'))}>
              enderlit
            </button>
            , код на{' '}
            <button type="button" className="link" onClick={run(() => api.openPage('repository'))}>
              GitHub
            </button>
          </p>
        </div>
      </div>
      <div className="setting">
        <span role="status">
          <b>Обновление</b>
          <small className="muted">{updateNote(state, saved.auto_update)}</small>
        </span>
        {state?.kind === 'ready' ? (
          <Button main onClick={run(api.restartToUpdate)}>
            Перезапустить
          </Button>
        ) : state?.kind === 'available' ? (
          <Button main onClick={run(() => api.checkUpdate(true))}>
            Обновить
          </Button>
        ) : (
          state && (
            <Button disabled={state.kind === 'checking' || state.kind === 'loading'} onClick={run(() => api.checkUpdate(saved.auto_update))}>
              Проверить
            </Button>
          )
        )}
      </div>
      {state && <Toggle title="Обновляться автоматически" note="Иначе программа только скажет о новой версии" on={saved.auto_update} change={(auto_update) => save({ auto_update })} />}
      <div className="about-rows">
        {rows.map(({ window, icon, name }) => (
          <button key={window} type="button" className="about-row" onClick={() => setOpen(window)}>
            <Icon name={icon} />
            <span className="grow">{name}</span>
            <Icon name="right" size={18} />
          </button>
        ))}
      </div>
      {open === 'news' && <News version={version} close={close} />}
      {open === 'report' && <Report close={close} />}
      {open === 'licenses' && <Licenses close={close} />}
      {open === 'import' && <Import close={close} imported={imported} />}
    </section>
  )
}

function News({ version, close }: { version: string; close: () => void }) {
  const { data } = useLoad(() => notesOf(version), version)
  return (
    <Dialog title="Что нового" close={close}>
      <div className="notes">{data && (data.length ? <Notes releases={data} /> : <p>Об этой версии ничего не записано.</p>)}</div>
    </Dialog>
  )
}

function Report({ close }: { close: () => void }) {
  const { data, error } = useLoad(api.diagnostics, 'diagnostics')
  // Подсказки программы лежат под окном, поэтому итог пишем в нём самом.
  const [note, setNote] = useState('')
  const copy = () =>
    navigator.clipboard.writeText(data ?? '').then(
      () => setNote('Скопировано. Вставьте сведения в сообщение'),
      () => setNote('Не удалось скопировать, выделите текст вручную'),
    )
  return (
    <Dialog
      title="Сообщить об ошибке"
      close={close}
      actions={
        <>
          <Button main onClick={() => api.openPage('issues').catch((error) => setNote(message(error)))}>
            Открыть GitHub
          </Button>
          <Button disabled={!data} onClick={copy}>
            Скопировать сведения
          </Button>
        </>
      }
    >
      <p>Опишите на GitHub, что вы делали и что пошло не так, и приложите эти сведения. Пароля от прокси и имени пользователя в них нет.</p>
      {error ? <p className="danger first-up">{error}</p> : <pre className="report">{data ?? 'Собираем сведения…'}</pre>}
      <p className="muted" role="status">
        {note}
      </p>
    </Dialog>
  )
}

function Licenses({ close }: { close: () => void }) {
  const { data, error } = useLoad(licenses, 'licenses')
  return (
    <Dialog title="Лицензии" close={close}>
      {error && <p className="danger first-up">{error}</p>}
      {data && (
        <div className="notes">
          <section>
            <h3>AnimeBox</h3>
            <p>Лицензия MIT: программу можно использовать, менять и распространять, сохранив имя автора.</p>
            <pre className="report">{data.own}</pre>
          </section>
          {data.projects.map(({ name, blocks }) => (
            <section key={name}>
              <h3>{name}</h3>
              <Blocks blocks={blocks} />
              {name === 'anicli-api' && <pre className="report">{data.anicli}</pre>}
            </section>
          ))}
        </div>
      )}
    </Dialog>
  )
}

function Import({ close, imported }: { close: () => void; imported: () => void }) {
  const [moving, setMoving] = useState(false)
  const [moved, setMoved] = useState<Imported | null>(null)
  const [error, setError] = useState('')

  async function start() {
    setError('')
    try {
      const folder = await api.pickFolder()
      if (!folder) return
      setMoving(true)
      setMoved(await api.importOld(folder))
      imported()
    } catch (error) {
      setError(message(error))
    } finally {
      setMoving(false)
    }
  }

  return (
    <Dialog
      title="Перенести из старой версии"
      close={close}
      actions={
        <Button main={!moved} disabled={moving} onClick={start}>
          {moving ? 'Переносим…' : moved ? 'Выбрать другую папку' : 'Выбрать папку'}
        </Button>
      }
    >
      <p>Укажите папку AnimeBox 1.x или 2.0. Перейдут история, скачанные серии и настройки. Сами видео останутся на месте, поэтому старую папку не удаляйте.</p>
      <div role="status">
        {moved && (
          <p>
            <b>{moved.episodes || moved.history ? `Перенесено: ${episodes(moved.episodes)}, записей истории: ${moved.history}.` : 'Новых данных нет.'}</b>
            {moved.missing > 0 && ` Не нашли файлов: ${moved.missing}.`} Видео лежат в {moved.library}
          </p>
        )}
        {error && <p className="danger first-up">{error}</p>}
      </div>
    </Dialog>
  )
}

export function SettingsPage() {
  const { data, error, reload } = useLoad(api.settings, 'settings')
  if (error) return <Failure text={error} retry={reload} />
  return data ? <Form start={data} /> : <Spinner />
}

const roomy = window.matchMedia('(min-width: 1361px)')
function onRoomy(changed: () => void) {
  roomy.addEventListener('change', changed)
  return () => roomy.removeEventListener('change', changed)
}

function Form({ start }: { start: Settings }) {
  const wide = useSyncExternalStore(onRoomy, () => roomy.matches)
  const [saved, setSaved] = useState(start)
  // Поле прокси помнит набранное, поэтому после переноса группу создаём заново.
  const [turn, setTurn] = useState(0)
  const toast = useToast()

  async function save(change: Partial<Settings>) {
    if (Object.entries(change).every(([key, value]) => String(saved[key as keyof Settings] ?? '') === String(value ?? ''))) return saved
    try {
      // Громкость меняет плеер, поэтому остальные значения берём свежие.
      const now = await api.saveSettings({ ...(await api.settings()), ...change })
      setSaved(now)
      toast('Сохранено')
      return now
    } catch (error) {
      toast(message(error))
    }
  }
  const imported = () =>
    void api.settings().then(
      (settings) => {
        setSaved(settings)
        setTurn((count) => count + 1)
      },
      () => {},
    )

  const watching = <Watching key="watching" saved={saved} save={save} />
  const downloading = <Downloading key="downloading" saved={saved} save={save} />
  const sources = <Sources key={`sources ${turn}`} saved={saved} save={save} />
  const about = <About key="about" saved={saved} save={save} imported={imported} />
  const appearance = <Appearance key="appearance" saved={saved} save={save} />
  // Каждая колонка растёт сама по себе: длинная группа не оставляет дыру в соседней.
  const columns = wide
    ? [
        [watching, downloading],
        [sources],
        [about, appearance],
      ]
    : [
        [watching, downloading, appearance],
        [sources, about],
      ]

  return (
    <>
      <Top title="Настройки" />
      <div className="board">
        {columns.map((groups, column) => (
          <div key={column} className="stack">
            {groups}
          </div>
        ))}
      </div>
    </>
  )
}
