import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { api, message, savedPoster } from '../api'
import { useJobs } from '../jobs'
import { clock, episodes, nextEpisode, size, useLoad, watched } from '../lib'
import { savedLink, titleLink, watchLink } from '../links'
import { useArt } from '../stage'
import { Bar, Icon, IconButton, Name, Poster, Shelf, Spinner, useToast } from '../ui'

const NEW_SLIDES = 5

type Slide = {
  key: string
  label: string
  title: string
  poster: string | null
  about: string
  text?: string | null
  progress?: number
  main: { to: string; name: string }
  all?: string
  forget?: string
}

/** Сверху сменяются продолжение и новинки, ниже полки: начатое, новое, скачанное. */
export function HomePage() {
  const { libraryTurn } = useJobs()
  const history = useLoad(api.history, 'history')
  const library = useLoad(api.library, libraryTurn)
  const fresh = useLoad(api.discover, 'discover')
  const toast = useToast()

  const recent = (history.data ?? []).map((item) => {
    const done = watched(item.position, item.duration)
    return {
      ...item,
      done,
      about: done ? `Серия ${item.number} досмотрена` : item.duration > 0 ? `Серия ${item.number}, осталось ${clock(item.duration - item.position)}` : `Серия ${item.number}`,
      progress: item.duration > 0 ? item.position / item.duration : 0,
      link: done ? titleLink(item.id) : watchLink(item.id, item.number, item.voice),
    }
  })
  const saved = library.data ?? []
  const [first, ...rest] = recent
  const slides: Slide[] = []
  if (first)
    slides.push({
      key: `recent ${first.id}`,
      label: first.done ? 'Вы смотрели' : 'Продолжить просмотр',
      title: first.title,
      poster: first.poster,
      about: first.about,
      progress: first.done ? undefined : first.progress,
      main: { to: first.link, name: first.done ? 'Выбрать серию' : 'Продолжить' },
      all: first.done ? undefined : titleLink(first.id),
      forget: first.id,
    })
  else if (saved[0]) {
    const next = nextEpisode(saved[0].episodes.filter((episode) => episode.available))
    slides.push({
      key: `saved ${saved[0].id}`,
      label: 'Уже на диске',
      title: saved[0].title,
      poster: savedPoster(saved[0]),
      about: `${episodes(saved[0].episodes.length)}, ${size(saved[0].size)}`,
      text: saved[0].description,
      main: next ? { to: watchLink(saved[0].id, next.number), name: `Смотреть серию ${next.number}` } : { to: savedLink(saved[0].id), name: 'Открыть' },
      all: next ? savedLink(saved[0].id) : undefined,
    })
  }
  for (const item of fresh.data?.[0]?.items.filter((item) => item.poster && item.id !== first?.id).slice(0, NEW_SLIDES) ?? [])
    slides.push({
      key: `fresh ${item.id}`,
      label: item.episode === null ? fresh.data![0].name : `Вышла серия ${item.episode}`,
      title: item.title,
      poster: item.poster,
      about: [item.year, item.kind, fresh.data![0].source].filter(Boolean).join(', '),
      text: item.description,
      main: { to: titleLink(item.id), name: 'Открыть' },
    })

  if (!history.data || !library.data) return null
  if (!slides.length)
    return fresh.data || fresh.error ? (
      <div className="hero hero-empty">
        <Name text="Что смотрим?" />
        <p className="lead">Найдите аниме и смотрите сразу или скачайте серии в дорогу.</p>
        <Link className="button button-main" to="/search">
          <Icon name="search" size={18} /> Найти аниме
        </Link>
      </div>
    ) : (
      <Spinner />
    )

  const forget = (id: string) => api.forget(id).then(history.reload, (error) => toast(message(error)))
  return (
    <div className="beside">
      <Hero slides={slides} forget={forget} />
      {rest.length > 0 && (
        <section>
          <h2>Вы начали</h2>
          <div className="started">
            {rest.map((item) => (
              <div key={item.id} className="started-item">
                <Link to={item.link}>
                  <Poster src={item.poster} title={item.title} />
                  <span className="grow">
                    <b>{item.title}</b>
                    <small className="muted">{item.about}</small>
                    {!item.done && <Bar value={item.progress} />}
                  </span>
                </Link>
                <IconButton icon="close" label={`Убрать «${item.title}» с главной`} onClick={() => forget(item.id)} />
              </div>
            ))}
          </div>
        </section>
      )}
      {fresh.data?.map((shelf) => (
        <Shelf key={shelf.name} title={shelf.name}>
          {shelf.items.map((item) => (
            <Link key={item.id} className="card" to={titleLink(item.id)}>
              <Poster src={item.poster} title={item.title} />
              <h3>{item.title}</h3>
              <p className="muted">{item.episode === null ? [item.year, item.kind].filter(Boolean).join(', ') : `Серия ${item.episode}`}</p>
            </Link>
          ))}
        </Shelf>
      ))}
      {saved.length > 0 && (
        <Shelf
          title="Можно без интернета"
          aside={
            <Link className="link muted" to="/library">
              Всё на диске
            </Link>
          }
        >
          {saved.slice(0, 12).map((title) => (
            <Link key={title.id} className="card" to={savedLink(title.id)}>
              <Poster src={savedPoster(title)} title={title.title} />
              <h3>{title.title}</h3>
              <p className="muted">{episodes(title.episodes.length)}</p>
            </Link>
          ))}
        </Shelf>
      )}
    </div>
  )
}

function Hero({ slides, forget }: { slides: Slide[]; forget: (id: string) => void }) {
  const [chosen, setChosen] = useState(0)
  const [held, setHeld] = useState(false)
  const index = Math.min(chosen, slides.length - 1)
  const slide = slides[index]
  const next = slides[(index + 1) % slides.length]
  useArt(slide.poster)
  // Следующий арт грузим заранее, чтобы смена не ждала сеть.
  useEffect(() => {
    if (!next.poster) return
    const image = new Image()
    image.referrerPolicy = 'no-referrer'
    image.src = next.poster
  }, [next.poster])
  return (
    <section className="hero" onMouseEnter={() => setHeld(true)} onMouseLeave={() => setHeld(false)} onFocus={() => setHeld(true)} onBlur={() => setHeld(false)}>
      <div key={slide.key} className="slide">
        <b className="label">{slide.label}</b>
        <Name text={slide.title} />
        <p className="lead">{slide.about}</p>
        {slide.text && <p className="hero-text">{slide.text}</p>}
        {slide.progress !== undefined && <Bar value={slide.progress} />}
        <div className="row">
          <Link className="button button-main" to={slide.main.to}>
            <Icon name="play" size={18} /> {slide.main.name}
          </Link>
          {slide.all && (
            <Link className="button" to={slide.all}>
              Все серии
            </Link>
          )}
          {slide.forget && <IconButton icon="close" label="Убрать с главной" onClick={() => forget(slide.forget!)} />}
        </div>
      </div>
      {slides.length > 1 && (
        <div className="slides" data-held={held}>
          {slides.map((item, i) => (
            <button key={item.key} type="button" aria-label={item.title} title={item.title} aria-current={i === index} onClick={() => setChosen(i)}>
              {/* Полоска и есть таймер: дошла до конца — показываем следующий. */}
              <i onAnimationEnd={() => setChosen((index + 1) % slides.length)} />
            </button>
          ))}
        </div>
      )}
    </section>
  )
}
