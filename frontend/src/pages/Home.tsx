import { useState } from 'react'
import { Link } from 'react-router-dom'
import { api, message, savedPoster } from '../api'
import { useJobs } from '../jobs'
import { clock, episodes, nextEpisode, size, useLoad, watched } from '../lib'
import { savedLink, titleLink, watchLink } from '../links'
import { useArt } from '../stage'
import { Bar, Button, Icon, Name, Poster, useToast } from '../ui'

type Pick = {
  key: string
  id: string
  title: string
  poster: string | null
  about: string
  progress: number
  link: string
  watch: string | null
  watchLabel: string
  recent: boolean
}

export function HomePage() {
  const { libraryTurn } = useJobs()
  const history = useLoad(api.history, 'history')
  const library = useLoad(api.library, libraryTurn)
  const toast = useToast()
  const [chosen, setChosen] = useState<string | null>(null)

  const recent: Pick[] = (history.data ?? []).map((item) => {
    const done = watched(item.position, item.duration)
    return {
      key: `recent ${item.id}`,
      id: item.id,
      title: item.title,
      poster: item.poster,
      about: done ? `Серия ${item.number} досмотрена` : item.duration > 0 ? `Серия ${item.number}, осталось ${clock(item.duration - item.position)}` : `Серия ${item.number}`,
      progress: item.duration > 0 ? item.position / item.duration : 0,
      link: titleLink(item.id),
      watch: done ? null : watchLink(item.id, item.number, item.voice),
      watchLabel: 'Продолжить',
      recent: true,
    }
  })
  const saved: Pick[] = (library.data ?? []).map((title) => {
    const next = nextEpisode(title.episodes.filter((episode) => episode.available))
    return {
      key: `saved ${title.id}`,
      id: title.id,
      title: title.title,
      poster: savedPoster(title),
      about: `${episodes(title.episodes.length)} на диске, ${size(title.size)}`,
      progress: 0,
      link: savedLink(title.id),
      watch: next ? watchLink(title.id, next.number) : null,
      watchLabel: `Смотреть серию ${next?.number}`,
      recent: false,
    }
  })
  const all = [...recent, ...saved]
  const pick = all.find((item) => item.key === chosen) ?? all[0]
  const loaded = history.data && library.data
  useArt(pick ? pick.poster : loaded ? null : undefined, true)

  if (!pick)
    return loaded ? (
      <div className="home">
        <Name text="Что смотрим?" />
        <p className="lead">Найдите аниме в строке сверху. Серии можно смотреть сразу или скачать в дорогу.</p>
      </div>
    ) : null

  const shelf = (label: string, items: Pick[]) =>
    items.length > 0 && (
      <section>
        <h2>{label}</h2>
        <div className="shelf">
          {items.map((item) => (
            <Link
              key={item.key}
              to={item.link}
              aria-label={item.title}
              aria-current={item === pick}
              onMouseEnter={() => setChosen(item.key)}
              onFocus={() => setChosen(item.key)}
            >
              <Poster src={item.poster} title={item.title} />
              {item.recent && <Bar value={item.progress} />}
            </Link>
          ))}
        </div>
      </section>
    )

  return (
    <div className="home">
      <Name text={pick.title} />
      <p className="lead">{pick.about}</p>
      <div className="row">
        {pick.watch && (
          <Link className="button button-main" to={pick.watch}>
            <Icon name="play" size={18} /> {pick.watchLabel}
          </Link>
        )}
        <Link className={`button ${pick.watch ? '' : 'button-main'}`} to={pick.link}>
          Все серии
        </Link>
        {pick.recent && (
          <Button onClick={() => api.forget(pick.id).then(history.reload, (error) => toast(message(error)))}>Убрать из недавних</Button>
        )}
      </div>
      <div className="glass shelves">
        {shelf('Недавно', recent)}
        {shelf('На диске', saved)}
      </div>
    </div>
  )
}
