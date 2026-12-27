import { useState } from 'react'
import { licenses } from '../about'
import { api, message, type Checked, type Imported, type Settings } from '../api'
import { episodes, useLoad } from '../lib'
import { Blocks, Notes, notesOf } from '../news'
import { updateNote, useUpdate } from '../update'
import { Button, Failure, Line, Select, Spinner, Tabs, useToast } from '../ui'

type Section = 'watch' | 'downloads' | 'sources' | 'app' | 'updates' | 'about'
const parts: { value: Section; name: string }[] = [
  { value: 'watch', name: 'Просмотр' },
  { value: 'downloads', name: 'Загрузки' },
  { value: 'sources', name: 'Источники' },
  { value: 'app', name: 'Приложение' },
  { value: 'updates', name: 'Обновления' },
  { value: 'about', name: 'О программе' },
]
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

function Sources({ disabled, change }: { disabled: string[]; change: (disabled: string[]) => void }) {
  const { data } = useLoad(api.sources, 'sources')
  const [results, setResults] = useState<Record<string, Checked | 'busy'>>({})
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
    <section>
      <div className="row spread">
        <h2>Источники</h2>
        <Button disabled={busy || !on.length} onClick={check}>
          {busy ? 'Проверяем…' : 'Проверить включённые'}
        </Button>
      </div>
      {data?.map(({ id, label }) => (
        <Line key={id} title={label} note={verdict(results[id]) ?? (id === 'anilib' ? 'Сайт не пускает сторонние программы, поэтому выключен' : undefined)}>
          <input
            type="checkbox"
            checked={!disabled.includes(id)}
            onChange={(e) => change(e.target.checked ? disabled.filter((item) => item !== id) : [...disabled, id])}
          />
        </Line>
      ))}
    </section>
  )
}

function Discord({ saved, save }: { saved: Settings; save: (change: Partial<Settings>) => void }) {
  const { data } = useLoad(api.discordAvailable, 'discord')
  if (!data) return null
  return (
    <section>
      <h2>Discord</h2>
      <Line title="Показывать в профиле, что я делаю" note="Друзья видят серию и озвучку, а вне плеера — раздел, в котором вы сейчас. Discord должен быть запущен">
        <input type="checkbox" checked={saved.discord} onChange={(e) => save({ discord: e.target.checked })} />
      </Line>
      {saved.discord && (
        <Line title="Скрывать название" note="Друзья не узнают, какое аниме вы смотрите или выбираете">
          <input type="checkbox" checked={saved.discord_hide} onChange={(e) => save({ discord_hide: e.target.checked })} />
        </Line>
      )}
    </section>
  )
}

function Update({ automatic, save }: { automatic: boolean; save: (change: Partial<Settings>) => void }) {
  const { version, state } = useUpdate()
  const { data: notes } = useLoad(() => notesOf(version), version)
  const toast = useToast()
  const run = (action: () => Promise<void>) => () => void action().catch((error) => toast(message(error)))
  return (
    <>
      <section>
        <div className="setting">
          <span role="status">
            <b>AnimeBox {version}</b>
            <small className="muted">{updateNote(state, automatic)}</small>
          </span>
          {state?.kind === 'ready' ? (
            <Button onClick={run(api.restartToUpdate)}>Перезапустить</Button>
          ) : state?.kind === 'available' ? (
            <Button onClick={run(() => api.checkUpdate(true))}>Обновить</Button>
          ) : (
            state && (
              <Button disabled={state.kind === 'checking' || state.kind === 'loading'} onClick={run(() => api.checkUpdate(automatic))}>
                Проверить
              </Button>
            )
          )}
        </div>
        {state && (
          <Line title="Обновляться автоматически" note="Новая версия скачается в фоне. Если выключить, программа только скажет о ней">
            <input type="checkbox" checked={automatic} onChange={(e) => save({ auto_update: e.target.checked })} />
          </Line>
        )}
      </section>
      {notes && notes.length > 0 && (
        <section>
          <h2>Что нового</h2>
          <div className="notes">
            <Notes releases={notes} />
          </div>
        </section>
      )}
    </>
  )
}

function About() {
  const { version } = useUpdate()
  const { data, error } = useLoad(licenses, 'licenses')
  const [shown, setShown] = useState<'own' | 'others' | null>(null)
  const toast = useToast()
  const open = (page: Parameters<typeof api.openPage>[0]) => () => void api.openPage(page).catch((error) => toast(message(error)))
  const toggle = (part: 'own' | 'others') => (
    <Button aria-expanded={shown === part} disabled={!data} onClick={() => setShown(shown === part ? null : part)}>
      {shown === part ? 'Скрыть' : 'Показать'}
    </Button>
  )
  return (
    <>
      <section>
        <div className="setting">
          <span>
            <b>AnimeBox {version}</b>
            <small className="muted">Бесплатная программа с открытым кодом: github.com/endercodezz/AnimeBox</small>
          </span>
          <Button onClick={open('repository')}>Открыть GitHub</Button>
        </div>
        <div className="setting">
          <span>
            <b>Автор — enderlit</b>
            <small className="muted">На GitHub — endercodezz</small>
          </span>
          <Button onClick={open('author')}>Профиль</Button>
        </div>
        <div className="setting">
          <span>
            <b>Нашли ошибку?</b>
            <small className="muted">Расскажите о ней на GitHub. Сведения для сообщения — в разделе «Приложение»</small>
          </span>
          <Button onClick={open('issues')}>Сообщить</Button>
        </div>
      </section>
      <section>
        <h2>Лицензии</h2>
        <div className="setting">
          <span>
            <b>AnimeBox — MIT</b>
            <small className="muted">{error ?? 'Можно использовать, менять и распространять, сохранив имя автора'}</small>
          </span>
          {toggle('own')}
        </div>
        {shown === 'own' && data && (
          <pre className="report" tabIndex={0}>
            {data.own}
          </pre>
        )}
        <div className="setting">
          <span>
            <b>Сторонние проекты</b>
            <small className="muted">anicli-api, mpv, FFmpeg, Tauri, React и другие</small>
          </span>
          {toggle('others')}
        </div>
        {shown === 'others' && data && (
          <div className="notes">
            {data.projects.map(({ name, blocks }) => (
              <section key={name}>
                <h3>{name}</h3>
                <Blocks blocks={blocks} />
                {name === 'anicli-api' && (
                  <pre className="report" tabIndex={0}>
                    {data.anicli}
                  </pre>
                )}
              </section>
            ))}
          </div>
        )}
      </section>
    </>
  )
}

function Diagnostics() {
  const toast = useToast()
  const [report, setReport] = useState<string | null>(null)
  return (
    <section>
      <h2>Если что-то сломалось</h2>
      <div className="setting">
        <span>
          <b>Сведения о программе</b>
          <small className="muted">Приложите их к сообщению об ошибке. Пароля от прокси и имени пользователя в них нет</small>
        </span>
        {report === null ? (
          <Button onClick={() => api.diagnostics().then(setReport, (error) => toast(message(error)))}>Показать</Button>
        ) : (
          <Button onClick={() => navigator.clipboard.writeText(report).then(() => toast('Скопировано'), () => toast('Не удалось скопировать, выделите текст вручную'))}>
            Скопировать
          </Button>
        )}
      </div>
      {report !== null && (
        <pre className="report" tabIndex={0}>
          {report}
        </pre>
      )}
    </section>
  )
}

export function SettingsPage() {
  const { data, error, reload } = useLoad(api.settings, 'settings')
  if (error) return <Failure text={error} retry={reload} />
  return data ? <Form start={data} /> : <Spinner />
}

function Form({ start }: { start: Settings }) {
  const [saved, setSaved] = useState(start)
  const [proxy, setProxy] = useState(start.proxy ?? '')
  const [solid, setSolid] = useState(localStorage.getItem('solid') === 'true')
  const toast = useToast()
  const [part, setPart] = useState<Section>('watch')
  const [moving, setMoving] = useState(false)
  const [moved, setMoved] = useState<Imported | null>(null)

  async function importOld() {
    try {
      const folder = await api.pickFolder()
      if (!folder) return
      setMoving(true)
      setMoved(await api.importOld(folder))
      setSaved(await api.settings())
    } catch (error) {
      toast(message(error))
    } finally {
      setMoving(false)
    }
  }

  async function save(change: Partial<Settings>) {
    if (Object.entries(change).every(([key, value]) => String(saved[key as keyof Settings] ?? '') === String(value ?? ''))) return
    try {
      // Громкость меняет плеер, поэтому остальные значения берём свежие.
      setSaved(await api.saveSettings({ ...(await api.settings()), ...change }))
      toast('Сохранено')
    } catch (error) {
      toast(message(error))
    }
  }

  return (
    <div className="settings">
      <h1>Настройки</h1>
      <Tabs label="Раздел настроек" value={part} options={parts} onChange={setPart} />
      <div className="panel" key={part}>
        {part === 'watch' && (
          <section>
            <Line title="Качество" note="Если такого нет, возьмём ближайшее ниже">
              <Select label="Качество" value={saved.quality} onChange={(quality) => save({ quality })} options={heights([2160, 1440, 1080, 720, 480, 360])} />
            </Line>
            <Line title="Озвучка или субтитры" note="Что включать в новом аниме. Если такого варианта нет, включим другой">
              <Select
                label="Озвучка или субтитры"
                value={saved.subtitles_first ? 'subtitles' : 'voice'}
                onChange={(value) => save({ subtitles_first: value === 'subtitles' })}
                options={[
                  { value: 'voice', name: 'Озвучка' },
                  { value: 'subtitles', name: 'Субтитры' },
                ]}
              />
            </Line>
            <Line title="Включать следующую серию">
              <input type="checkbox" checked={saved.autoplay} onChange={(e) => save({ autoplay: e.target.checked })} />
            </Line>
          </section>
        )}
        {part === 'downloads' && (
          <section>
            <div className="setting">
              <span>
                <b>Папка</b>
                <small className="muted">{saved.library}</small>
              </span>
              <Button onClick={() => api.pickFolder().then((library) => (library ? save({ library }) : undefined), (error) => toast(message(error)))}>Выбрать</Button>
            </div>
            <Line title="Серий одновременно">
              <Select label="Серий одновременно" value={saved.parallel} onChange={(parallel) => save({ parallel })} options={[1, 2, 3, 4, 5, 6].map((value) => ({ value, name: String(value) }))} />
            </Line>
            <Line title="Сжимать для Steam Deck" note="Файлы станут меньше, но сжатие серии может идти дольше, чем загрузка">
              <input type="checkbox" checked={saved.compress} onChange={(e) => save({ compress: e.target.checked })} />
            </Line>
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
          </section>
        )}
        {part === 'sources' && <Sources disabled={saved.disabled} change={(disabled) => save({ disabled })} />}
        {part === 'updates' && <Update automatic={saved.auto_update} save={save} />}
        {part === 'about' && <About />}
        {part === 'app' && (
          <>
            <section>
              <Line title="Прокси" note="http:// или socks5://. Видео через socks5 не пойдёт">
                <input value={proxy} placeholder="Не используется" onChange={(e) => setProxy(e.target.value)} onBlur={() => save({ proxy: proxy.trim() || null })} />
              </Line>
              <Line title="Стекло у нижней панели" note="Без него панель и кнопка «Назад» сплошные. Так легче видеокарте и батарее">
                <input
                  type="checkbox"
                  checked={!solid}
                  onChange={(e) => {
                    const next = !e.target.checked
                    setSolid(next)
                    localStorage.setItem('solid', String(next))
                    document.documentElement.dataset.solid = String(next)
                  }}
                />
              </Line>
            </section>
            <Discord saved={saved} save={save} />
            <section>
              <h2>Старая версия</h2>
              <div className="setting">
                <span role="status">
                  <b>Перенести данные из AnimeBox 1.x или 2.0</b>
                  <small className="muted">
                    {moved
                      ? moved.episodes || moved.history
                        ? `Перенесено: ${episodes(moved.episodes)}, записей истории: ${moved.history}.${moved.missing ? ` Не нашли файлов: ${moved.missing}.` : ''} Видео осталось в ${moved.library}, не удаляйте эту папку.`
                        : `Новых данных нет.${moved.missing ? ` Не нашли файлов: ${moved.missing}.` : ''}`
                      : 'Укажите папку старой версии. Перейдут история, скачанные серии и настройки, сами файлы останутся на месте.'}
                  </small>
                </span>
                <Button disabled={moving} onClick={importOld}>
                  {moving ? 'Переносим…' : 'Выбрать папку'}
                </Button>
              </div>
            </section>
            <Diagnostics />
          </>
        )}
      </div>
    </div>
  )
}
