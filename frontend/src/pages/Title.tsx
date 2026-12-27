import { useEffect, useState } from 'react'
import { Link, useParams } from 'react-router-dom'
import { api, message, type Episode, type List, type Title } from '../api'
import { useJobs } from '../jobs'
import { clock, episodes, finished, isWaiting, listNames, nextEpisode, useLoad } from '../lib'
import { watchLink } from '../links'
import { showPlace } from '../presence'
import { Rate } from '../rate'
import { Button, Covered, Empty, Failure, Icon, LargePoster, Name, Select, Spinner, useToast } from '../ui'

export function TitlePage() {
  const id = useParams().id!
  const { libraryTurn } = useJobs()
  const { data, error, reload } = useLoad(() => api.title(id), `${id}#${libraryTurn}`)
  // Пока обновляются отметки о скачанном, показываем прежние данные.
  const [shown, setShown] = useState<Title | null>(null)
  if (data && data !== shown) setShown(data)
  const title = data ?? (shown?.id === id ? shown : null)
  if (title) return <Details key={id} title={title} reload={reload} />
  return error ? <Failure text={error} retry={reload} /> : <Spinner />
}

function Details({ title, reload }: { title: Title; reload: () => void }) {
  const next = nextEpisode(title.episodes)
  const first = next?.number
  const voices = useLoad(async () => (first === undefined ? [] : api.voices(title.id, first)), `${title.id}#${first}`)
  const [voice, setVoice] = useState<string | null>(null)
  // Пока сами не выбрали, подсвечена та, с которой начнём: прошлая или первая у сайта.
  const chosen = voice ?? voices.data?.[0]?.name ?? null
  const [pointed, setPointed] = useState<Episode | null>(null)
  const [selected, setSelected] = useState<number[] | null>(null)
  // Серии выбирают, чтобы скачать или чтобы отметить.
  const [marking, setMarking] = useState(false)
  const [list, setList] = useState(title.list)
  const [rating, setRating] = useState(false)
  // После оценки аниме само попадает в список.
  const [loaded, setLoaded] = useState(title)
  if (loaded !== title) {
    setLoaded(title)
    setList(title.list)
  }
  const { jobs } = useJobs()
  const toast = useToast()
  useEffect(() => showPlace({ kind: 'title', title: title.title, poster: title.poster }), [title.title, title.poster])

  const toggle = (number: number) =>
    setSelected((old) => (old?.includes(number) ? old.filter((n) => n !== number) : [...(old ?? []), number]))
  const choose = (mark: boolean) => {
    setMarking(mark)
    setSelected([])
  }
  const seen = title.episodes.filter((episode) => episode.watched).length

  async function changeList(next: List | null) {
    const before = list
    setList(next)
    try {
      await api.setList(title.id, next)
    } catch (error) {
      setList(before)
      toast(message(error))
    }
  }

  async function mark(numbers: number[], watched: boolean) {
    try {
      await api.markWatched(title.id, numbers, watched)
      setSelected(null)
      reload()
    } catch (error) {
      toast(message(error))
    }
  }

  const missing = title.episodes.filter((episode) => !episode.downloaded).map((episode) => episode.number)

  async function download(numbers: number[]) {
    try {
      const added = await api.download(title.id, numbers, chosen)
      toast(added ? `В очереди: ${episodes(added)}` : 'Эти серии уже скачаны или стоят в очереди')
      setSelected(null)
    } catch (error) {
      toast(message(error))
    }
  }

  const jobOf = (episode: Episode) =>
    jobs.find((job) => job.title_id === title.id && job.number === episode.number && isWaiting(job))
  const anySaved = title.episodes.some((episode) => episode.downloaded)
  const anyQueued = title.episodes.some((episode) => !episode.downloaded && jobOf(episode))
  const hint = pointed && [
    `Серия ${pointed.number}`,
    pointed.name,
    pointed.downloaded ? 'скачана' : jobOf(pointed) && 'в загрузках',
    finished(pointed)
      ? 'просмотрена'
      : pointed.position > 0 && `остановились на ${clock(pointed.position)}`,
  ]

  return (
    <Covered poster={<LargePoster src={title.poster} title={title.title} original={title.original} year={title.year} />}>
      <Name text={title.title} />
      <p className="muted">{[title.original, title.year, title.genres.slice(0, 3).join(', '), title.source].filter(Boolean).join(' / ')}</p>
      <p className="description">{title.description}</p>
      <div className="row">
        {next && (
          <Link className="button button-main" to={watchLink(title.id, next.number, voice)}>
            <Icon name="play" size={18} />
            {next.position > 0 && !finished(next) ? `Продолжить серию ${next.number}` : `Смотреть серию ${next.number}`}
          </Link>
        )}
        <Select
          label="Список"
          icon="lists"
          placeholder="Добавить в список"
          value={list ?? ''}
          onChange={(value) => changeList(value || null)}
          options={[
            ...(Object.keys(listNames) as List[]).map((value) => ({ value, name: listNames[value] })),
            ...(list ? [{ value: '' as const, name: 'Убрать из списка' }] : []),
          ]}
        />
        <Button onClick={() => setRating(true)}>
          <Icon name="star" size={18} /> {title.score === null ? 'Оценить' : `Оценка ${title.score}`}
        </Button>
        {rating && <Rate item={{ ...title, list }} close={() => setRating(false)} saved={reload} />}
      </div>

      {next && (
        <section className="panel">
          <h2>Озвучка</h2>
          {voices.data?.length ? (
            <div className="chips">
              {voices.data.map(({ name }) => (
                <button key={name} type="button" className="chip" aria-pressed={name === chosen} onClick={() => setVoice(name)}>
                  {name}
                </button>
              ))}
            </div>
          ) : (
            <p className="muted first-up">
              {voices.error ?? (voices.data ? 'Для этой серии озвучек пока нет.' : 'Ищем озвучки…')}{' '}
              {voices.error && (
                <button className="link" onClick={voices.reload}>
                  Повторить
                </button>
              )}
            </p>
          )}
        </section>
      )}

      {title.episodes.length ? (
        <section className="panel" onMouseLeave={() => setPointed(null)}>
          <div className="row spread">
            <h2>{hint ? hint.filter(Boolean).join(', ') : selected ? (marking ? 'Какие серии отметить?' : 'Какие серии скачать?') : seen ? `Просмотрено ${seen}/${title.episodes.length}` : episodes(title.episodes.length)}</h2>
            {selected ? (
              <div className="row">
                <Button onClick={() => setSelected(null)}>Отмена</Button>
                <Button onClick={() => setSelected(marking ? title.episodes.map((episode) => episode.number) : missing)}>Все</Button>
                {marking ? (
                  <>
                    <Button disabled={!selected.length} onClick={() => mark(selected, false)}>
                      Не смотрел
                    </Button>
                    <Button main disabled={!selected.length} onClick={() => mark(selected, true)}>
                      Просмотрено
                    </Button>
                  </>
                ) : (
                  <Button main disabled={!selected.length} onClick={() => download(selected)}>
                    Скачать{selected.length ? ` ${selected.length}` : ''}
                  </Button>
                )}
              </div>
            ) : (
              <div className="row">
                <Button icon="check" onClick={() => choose(true)}>
                  Отметить
                </Button>
                <Button icon="download" disabled={!missing.length} onClick={() => choose(false)}>
                  Скачать
                </Button>
              </div>
            )}
          </div>
          <div className="episodes">
            {title.episodes.map((episode) => {
              const share = episode.duration > 0 && !finished(episode) ? episode.position / episode.duration : 0
              const common = {
                className: 'episode',
                'data-watched': finished(episode),
                'data-saved': episode.downloaded,
                'data-queued': !episode.downloaded && !!jobOf(episode),
                style: { '--share': `${share * 100}%` } as React.CSSProperties,
                onMouseEnter: () => setPointed(episode),
                onFocus: () => setPointed(episode),
              }
              return selected ? (
                <button
                  key={episode.number}
                  {...common}
                  aria-pressed={selected.includes(episode.number)}
                  disabled={!marking && (episode.downloaded || !!jobOf(episode))}
                  onClick={() => toggle(episode.number)}
                >
                  {episode.number}
                </button>
              ) : (
                <Link key={episode.number} {...common} aria-label={`Серия ${episode.number}`} to={watchLink(title.id, episode.number, voice)}>
                  {episode.number}
                </Link>
              )
            })}
          </div>
          {(anySaved || anyQueued) && (
            <p className="legend">
              {anySaved && (
                <span>
                  <i /> На диске
                </span>
              )}
              {anyQueued && (
                <span>
                  <i data-queued /> В загрузках
                </span>
              )}
            </p>
          )}
        </section>
      ) : (
        <Empty title="Серий пока нет">
          <p>Источник знает о тайтле, но видео ещё не добавил. Попробуйте другой источник в поиске.</p>
        </Empty>
      )}
    </Covered>
  )
}
