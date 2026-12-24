import { useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { api } from '../api'
import { mergeResults, useLoad } from '../lib'
import { titleLink } from '../links'
import { useArt } from '../stage'
import { Empty, Failure, Poster, Spinner } from '../ui'

export function SearchPage() {
  const query = useSearchParams()[0].get('q') ?? ''
  return query ? <Results key={query} query={query} /> : null
}

function Results({ query }: { query: string }) {
  const { data, error, reload } = useLoad(() => api.search(query), query)
  const [hovered, setHovered] = useState<string | null>(null)
  const cards = data ? mergeResults(data) : []
  useArt(hovered ?? cards[0]?.poster ?? undefined)
  if (error) return <Failure text={error} retry={reload} />
  if (!data) return <Spinner text="Ищем на всех сайтах" />
  const failed = data.filter((source) => source.error)
  return (
    <>
      <h1>«{query}»</h1>
      {failed.length > 0 && (
        <p className="muted">
          Не ответили: {failed.map((source) => `${source.label} (${source.error})`).join(', ')}.{' '}
          <button className="link" onClick={reload}>
            Повторить
          </button>
        </p>
      )}
      {cards.length ? (
        <div className="grid">
          {cards.map((card) => (
            <article key={card.id} className="card" onMouseEnter={() => setHovered(card.poster)}>
              <Link to={titleLink(card.id)} onFocus={() => setHovered(card.poster)}>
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
