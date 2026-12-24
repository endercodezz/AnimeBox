import { useState, type ReactNode } from 'react'
import { api, message, type Checked, type Imported, type Settings } from '../api'
import { episodes, useLoad } from '../lib'
import { useArt } from '../stage'
import { Button, Failure, Spinner, useToast } from '../ui'

const Line = ({ title, note, children }: { title: string; note?: string; children: ReactNode }) => (
  <label className="setting">
    <span>
      <b>{title}</b>
      {note && <small className="muted">{note}</small>}
    </span>
    {children}
  </label>
)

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
  const [moving, setMoving] = useState(false)
  const [moved, setMoved] = useState<Imported | null>(null)
  useArt(undefined)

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
    <div className="glass panel settings">
      <h1>Настройки</h1>
      <section>
        <h2>Просмотр</h2>
        <Line title="Качество" note="Если такого нет, возьмём ближайшее ниже">
          <select value={saved.quality} onChange={(e) => save({ quality: Number(e.target.value) })}>
            {[2160, 1440, 1080, 720, 480, 360].map((quality) => (
              <option key={quality} value={quality}>
                {quality}p
              </option>
            ))}
          </select>
        </Line>
        <Line title="Включать следующую серию">
          <input type="checkbox" checked={saved.autoplay} onChange={(e) => save({ autoplay: e.target.checked })} />
        </Line>
      </section>
      <section>
        <h2>Загрузки</h2>
        <div className="setting">
          <span>
            <b>Папка</b>
            <small className="muted">{saved.library}</small>
          </span>
          <Button onClick={() => api.pickFolder().then((library) => (library ? save({ library }) : undefined), (error) => toast(message(error)))}>Выбрать</Button>
        </div>
        <Line title="Серий одновременно">
          <select value={saved.parallel} onChange={(e) => save({ parallel: Number(e.target.value) })}>
            {[1, 2, 3, 4, 5, 6].map((count) => (
              <option key={count}>{count}</option>
            ))}
          </select>
        </Line>
        <Line title="Сжимать для Steam Deck" note="Файлы станут меньше, но сжатие серии может идти дольше, чем загрузка">
          <input type="checkbox" checked={saved.compress} onChange={(e) => save({ compress: e.target.checked })} />
        </Line>
        {saved.compress && (
          <>
            <Line title="Высота кадра" note="У экрана Steam Deck — 800 точек">
              <select value={saved.compress_height} onChange={(e) => save({ compress_height: Number(e.target.value) })}>
                {options([1080, 720, 480], saved.compress_height).map((height) => (
                  <option key={height} value={height}>
                    {height}p
                  </option>
                ))}
              </select>
            </Line>
            <Line title="Картинка">
              <select value={saved.compress_crf} onChange={(e) => save({ compress_crf: Number(e.target.value) })}>
                {options([20, 23, 28], saved.compress_crf).map((crf) => (
                  <option key={crf} value={crf}>
                    {{ 20: 'Лучше', 23: 'Обычная', 28: 'Файл меньше' }[crf] ?? `CRF ${crf}`}
                  </option>
                ))}
              </select>
            </Line>
          </>
        )}
      </section>
      <Sources disabled={saved.disabled} change={(disabled) => save({ disabled })} />
      <section>
        <h2>Приложение</h2>
        <Line title="Прокси" note="http:// или socks5://. Видео через socks5 не пойдёт">
          <input value={proxy} placeholder="Не используется" onChange={(e) => setProxy(e.target.value)} onBlur={() => save({ proxy: proxy.trim() || null })} />
        </Line>
        <Line title="Сплошные панели вместо стекла" note="Для слабой видеокарты и экономии батареи">
          <input
            type="checkbox"
            checked={solid}
            onChange={(e) => {
              setSolid(e.target.checked)
              localStorage.setItem('solid', String(e.target.checked))
              document.documentElement.dataset.solid = String(e.target.checked)
            }}
          />
        </Line>
      </section>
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
    </div>
  )
}
