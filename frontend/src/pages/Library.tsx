import { useState } from 'react'
import { Link, useParams } from 'react-router-dom'
import { api, message, savedPoster, type SavedTitle } from '../api'
import { useJobs } from '../jobs'
import { episodes, finished, nextEpisode, plural, size, useLoad } from '../lib'
import { savedLink, titleLink, watchLink } from '../links'
import { useArt } from '../stage'
import { Bar, Button, Empty, Failure, Icon, IconButton, Name, Poster, Spinner, useToast } from '../ui'

const orders = {
  recent: { name: 'Сначала новые', compare: () => 0 },
  title: { name: 'По названию', compare: (a: SavedTitle, b: SavedTitle) => a.title.localeCompare(b.title, 'ru') },
  size: { name: 'Сначала большие', compare: (a: SavedTitle, b: SavedTitle) => b.size - a.size },
}
type Order = keyof typeof orders

const clean = (text: string) => text.toLowerCase().replaceAll('ё', 'е')

export function LibraryPage() {
  const { libraryTurn } = useJobs()
  const { data, error, reload } = useLoad(api.library, libraryTurn)
  const [hovered, setHovered] = useState<string | null>(null)
  const [filter, setFilter] = useState('')
  const [fresh, setFresh] = useState(false)
  const [order, setOrder] = useState<Order>(() => {
    const saved = localStorage.getItem('order')
    return saved && saved in orders ? (saved as Order) : 'recent'
  })
  const [scanning, setScanning] = useState(false)
  const toast = useToast()
  // Библиотека приходит от недавних к старым, поэтому для «Сначала новые» порядок не трогаем.
  const shown = (data ?? [])
    .filter((title) => clean(title.title).includes(clean(filter.trim())) && (!fresh || title.episodes.some((episode) => !finished(episode))))
    .sort(orders[order].compare)
  useArt(hovered ?? (shown.length ? savedPoster(shown[0]) : undefined))

  async function rescan() {
    setScanning(true)
    try {
      const { added, removed, unknown } = await api.rescan()
      const parts = [added && `добавлено: ${episodes(added)}`, removed && `убрано удалённых: ${removed}`].filter(Boolean)
      const strange = unknown.length ? ` Не узнали ${plural(unknown.length, 'папку', 'папки', 'папок')}: ${unknown.join(', ')}.` : ''
      toast(`${parts.length ? `Проверили папку, ${parts.join(', ')}.` : 'Проверили папку, изменений нет.'}${strange}`)
      reload()
    } catch (error) {
      toast(message(error))
    } finally {
      setScanning(false)
    }
  }
  const scan = (
    <Button disabled={scanning} onClick={rescan}>
      {scanning ? 'Проверяем…' : 'Проверить папку'}
    </Button>
  )
  if (error) return <Failure text={error} retry={reload} />
  if (!data) return <Spinner />
  if (!data.length)
    return (
      <Empty title="Здесь будут скачанные серии">
        <p>Их можно смотреть без интернета. Откройте аниме, нажмите «Скачать» и отметьте серии.</p>
        <p>Если серии уже лежат в папке библиотеки, проверьте её.</p>
        {scan}
      </Empty>
    )
  return (
    <>
      <div className="row spread">
        <h1>На диске</h1>
        <span className="muted">{size(data.reduce((sum, title) => sum + title.size, 0))}</span>
      </div>
      <div className="row">
        <input value={filter} placeholder="Название" aria-label="Найти в библиотеке" onChange={(e) => setFilter(e.target.value)} />
        <button type="button" className="chip" aria-pressed={fresh} onClick={() => setFresh(!fresh)}>
          Непросмотренные
        </button>
        <select
          aria-label="Порядок"
          value={order}
          onChange={(e) => {
            setOrder(e.target.value as Order)
            localStorage.setItem('order', e.target.value)
          }}
        >
          {Object.entries(orders).map(([value, { name }]) => (
            <option key={value} value={value}>
              {name}
            </option>
          ))}
        </select>
        {scan}
      </div>
      {!shown.length && <p className="muted">Ничего не подошло. Измените название или снимите отбор.</p>}
      <div className="grid">
        {shown.map((title) => (
          <Link key={title.id} className="card" to={savedLink(title.id)} onMouseEnter={() => setHovered(savedPoster(title))} onFocus={() => setHovered(savedPoster(title))}>
            <Poster src={savedPoster(title)} title={title.title} />
            <h3>{title.title}</h3>
            <p className="muted">
              {episodes(title.episodes.length)}, {size(title.size)}
            </p>
          </Link>
        ))}
      </div>
    </>
  )
}

/** Страница скачанного тайтла работает без сети. */
export function SavedTitlePage() {
  const id = useParams().id!
  const { libraryTurn } = useJobs()
  const { data, error, reload } = useLoad(api.library, libraryTurn)
  const toast = useToast()
  const [deleting, setDeleting] = useState<number | null>(null)
  const title = data?.find((item) => item.id === id)
  useArt(title && savedPoster(title), true)
  if (error) return <Failure text={error} retry={reload} />
  if (!data) return <Spinner />
  if (!title)
    return (
      <Empty title="Скачанных серий не осталось">
        <Link className="button" to={titleLink(id)}>
          Открыть тайтл
        </Link>
      </Empty>
    )
  const next = nextEpisode(title.episodes.filter((episode) => episode.available))
  return (
    <div className="title">
      <Name text={title.title} />
      <p className="muted">{[title.year, episodes(title.episodes.length), size(title.size)].filter(Boolean).join(' / ')}</p>
      <p className="description">{title.description}</p>
      <div className="row">
        {next && (
          <Link className="button button-main" to={watchLink(id, next.number)}>
            <Icon name="play" size={18} /> Смотреть серию {next.number}
          </Link>
        )}
        <Link className="button" to={titleLink(id)}>
          Все серии на сайте
        </Link>
      </div>
      <section className="glass panel list">
        {title.episodes.map((episode) => (
          <div key={episode.number} className="list-item">
            <b className="number">{episode.number}</b>
            {episode.available ? (
              <Link className="grow" aria-label={`Смотреть серию ${episode.number}`} to={watchLink(id, episode.number)}>
                <span>
                  {[episode.voice, episode.quality > 0 && `${episode.quality}p`, size(episode.size), finished(episode) && 'просмотрена'].filter(Boolean).join(', ')}
                </span>
                {episode.position > 0 && episode.duration > 0 && <Bar value={episode.position / episode.duration} />}
              </Link>
            ) : (
              <div className="grow">
                <span className="muted">Файла нет на месте. Возможно, отключён диск.</span>
              </div>
            )}
            {deleting === episode.number ? (
              <>
                <Button autoFocus onClick={() => setDeleting(null)}>
                  Оставить
                </Button>
                <Button
                  main
                  onClick={() => {
                    setDeleting(null)
                    api.deleteEpisode(id, episode.number).then(reload, (error) => toast(message(error)))
                  }}
                >
                  Удалить с диска
                </Button>
              </>
            ) : (
              <IconButton icon="trash" label={`Удалить серию ${episode.number}`} onClick={() => setDeleting(episode.number)} />
            )}
          </div>
        ))}
      </section>
    </div>
  )
}
