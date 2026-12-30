import { useEffect, useMemo, useRef, useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { api, type SourceResult } from '../api'
import { mergeResults, useLoad } from '../lib'
import { titleLink } from '../links'
import { Empty, Failure, FreshShelves, Icon, IconButton, Poster, Spinner } from '../ui'

const RECENT = 'recent-searches'
function recentSearches(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(RECENT) ?? '[]')
    return Array.isArray(saved) ? saved.filter((item) => typeof item === 'string') : []
  } catch {
    return []
  }
}

export function SearchPage() {
  const [params, setParams] = useSearchParams()
  const query = params.get('q') ?? ''
  const [text, setText] = useState(query)
  const [recent, setRecent] = useState(recentSearches)
  useEffect(() => setText(query), [query])

  const search = (value: string) => {
    const wanted = value.trim()
    if (!wanted) return
    const list = [wanted, ...recent.filter((item) => item !== wanted)].slice(0, 8)
    localStorage.setItem(RECENT, JSON.stringify(list))
    setRecent(list)
    setParams({ q: wanted })
  }
  const forget = () => {
    localStorage.removeItem(RECENT)
    setRecent([])
  }
  return (
    <>
      <form
        className="search"
        role="search"
        onSubmit={(event) => {
          event.preventDefault()
          search(text)
        }}
      >
        <Icon name="search" size={26} />
        <input autoFocus={!query} value={text} onChange={(e) => setText(e.target.value)} placeholder="Название аниме" aria-label="Название аниме" />
        {text && (
          <IconButton
            icon="close"
            label="Очистить"
            onClick={() => {
              setText('')
              setParams({})
              document.querySelector<HTMLInputElement>('.search input')?.focus()
            }}
          />
        )}
      </form>
      {query ? (
        <Results key={query} query={query} />
      ) : (
        <Ideas recent={recent} search={search} forget={forget} />
      )}
    </>
  )
}

/** Пока ничего не ищут: прошлые запросы и то, из чего можно выбрать. */
function Ideas({ recent, search, forget }: { recent: string[]; search: (text: string) => void; forget: () => void }) {
  const { data } = useLoad(api.discover, 'discover')
  // Новые серии уже есть на главной, здесь начинаем с лучшего.
  const shelves = data && data.length > 1 ? data.slice(1) : data
  return (
    <>
      {recent.length ? (
        <section className="recent">
          <div className="row spread">
            <h2>Недавно искали</h2>
            <button type="button" className="link muted" onClick={forget}>
              Очистить
            </button>
          </div>
          <div className="chips">
            {recent.map((item) => (
              <button key={item} type="button" className="chip" onClick={() => search(item)}>
                {item}
              </button>
            ))}
          </div>
        </section>
      ) : (
        <p className="muted">Ищем сразу на всех включённых сайтах. Подойдёт и русское, и оригинальное название.</p>
      )}
      {shelves && <FreshShelves shelves={shelves} />}
    </>
  )
}

function Results({ query }: { query: string }) {
  // Ответы в том порядке, в котором пришли: карточки, которые уже видно, не переезжают.
  const [early, setEarly] = useState<SourceResult[]>([])
  const [busy, setBusy] = useState(true)
  const attempt = useRef(0)
  const { data, error, reload } = useLoad(() => {
    const mine = ++attempt.current
    setBusy(true)
    // При повторе новый ответ встаёт на место прежнего.
    const add = (result: SourceResult) => (old: SourceResult[]) =>
      old.some(({ source }) => source === result.source) ? old.map((item) => (item.source === result.source ? result : item)) : [...old, result]
    return api
      .search(query, (result) => mine === attempt.current && setEarly(add(result)))
      .finally(() => mine === attempt.current && setBusy(false))
  }, query)
  const answers = useMemo(() => {
    const late = data?.filter(({ source }) => !early.some((result) => result.source === source)) ?? []
    return [...early, ...late]
  }, [data, early])
  const cards = useMemo(() => mergeResults(answers), [answers])
  if (error) return <Failure text={error} retry={reload} />
  const searching = busy || !data
  if (searching && !cards.length) return <Spinner text="Ищем на всех сайтах" />
  const failed = searching ? [] : answers.filter((source) => source.error)
  return (
    <>
      {/* Строка есть всегда, чтобы карточки не прыгали, когда поиск закончится. */}
      {(cards.length > 0 || failed.length > 0) && (
        <p className="muted" role="status">
          {searching ? 'Ищем на остальных сайтах…' : `Нашлось: ${cards.length}.`}
          {failed.length > 0 && (
            <>
              {' '}
              Не ответили: {failed.map((source) => `${source.label} (${source.error})`).join(', ')}.{' '}
              <button className="link" onClick={reload}>
                Повторить
              </button>
            </>
          )}
        </p>
      )}
      {cards.length ? (
        <div className="grid">
          {cards.map((card) => (
            <article key={card.id} className="card">
              <Link to={titleLink(card.id)}>
                <Poster src={card.poster} title={card.title} />
                <h3>{card.title}</h3>
              </Link>
              <p className="muted">{[card.year, card.kind].filter(Boolean).join(', ')}</p>
              <p className="sources">
                {card.sources.length === 1
                  ? card.sources[0].label
                  : card.sources.map((source) => (
                      <Link key={source.id} to={titleLink(source.id)}>
                        {source.label}
                      </Link>
                    ))}
              </p>
            </article>
          ))}
        </div>
      ) : (
        <Empty title="Ничего не нашлось">
          <p>Попробуйте другое написание или оригинальное название.</p>
        </Empty>
      )}
    </>
  )
}
