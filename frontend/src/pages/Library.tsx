import { useState } from 'react'
import { Link, useParams } from 'react-router-dom'
import { api, message, savedPoster } from '../api'
import { useJobs } from '../jobs'
import { episodes, finished, nextEpisode, size, useLoad } from '../lib'
import { savedLink, titleLink, watchLink } from '../links'
import { useArt } from '../stage'
import { Bar, Button, Empty, Failure, Icon, IconButton, Name, Poster, Spinner, useToast } from '../ui'

export function LibraryPage() {
  const { libraryTurn } = useJobs()
  const { data, error, reload } = useLoad(api.library, libraryTurn)
  const [hovered, setHovered] = useState<string | null>(null)
  useArt(hovered ?? (data?.length ? savedPoster(data[0]) : undefined))
  if (error) return <Failure text={error} retry={reload} />
  if (!data) return <Spinner />
  if (!data.length)
    return (
      <Empty title="Здесь будут скачанные серии">
        <p>Их можно смотреть без интернета. Откройте аниме, нажмите «Скачать» и отметьте серии.</p>
      </Empty>
    )
  return (
    <>
      <div className="row spread">
        <h1>На диске</h1>
        <span className="muted">{size(data.reduce((sum, title) => sum + title.size, 0))}</span>
      </div>
      <div className="grid">
        {data.map((title) => (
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
