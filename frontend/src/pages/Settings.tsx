import { useState, type ReactNode } from 'react'
import { api, message, type Imported, type Settings } from '../api'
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
      </section>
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
    </div>
  )
}
