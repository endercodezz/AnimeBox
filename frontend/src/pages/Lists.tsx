import { useState } from 'react'
import { Link } from 'react-router-dom'
import { api, type List } from '../api'
import { listNames, useLoad } from '../lib'
import { titleLink } from '../links'
import { useArt } from '../stage'
import { Bar, Empty, Failure, Poster, Spinner } from '../ui'

const saved = () => {
  const name = sessionStorage.getItem('list')
  return name && name in listNames ? (name as List) : null
}

export function ListsPage() {
  const { data, error, reload } = useLoad(api.lists, 'lists')
  // Возвращаясь с тайтла, попадаем в тот же список.
  const [list, setList] = useState<List | null>(saved)
  const [hovered, setHovered] = useState<string | null>(null)
  const shown = data?.filter((title) => !list || title.list === list) ?? []
  useArt(hovered ?? shown[0]?.poster ?? undefined)
  if (error) return <Failure text={error} retry={reload} />
  if (!data) return <Spinner />
  if (!data.length)
    return (
      <Empty title="Здесь будут ваши списки">
        <p>Откройте аниме и нажмите «Добавить в список». Скачивать серии для этого не нужно.</p>
      </Empty>
    )
  const choose = (value: List | null) => {
    setList(value)
    sessionStorage.setItem('list', value ?? '')
  }
  const chip = (value: List | null, name: string) => (
    <button key={name} type="button" className="chip" aria-pressed={list === value} onClick={() => choose(value)}>
      {name}
      <small>{value ? data.filter((title) => title.list === value).length : data.length}</small>
    </button>
  )
  return (
    <>
      <h1>Мои списки</h1>
      <div className="chips">
        {chip(null, 'Все')}
        {(Object.keys(listNames) as List[]).map((value) => chip(value, listNames[value]))}
      </div>
      {shown.length ? (
        <div className="grid">
          {shown.map((title) => (
            <Link key={title.id} className="card" to={titleLink(title.id)} onMouseEnter={() => setHovered(title.poster)} onFocus={() => setHovered(title.poster)}>
              <Poster src={title.poster} title={title.title} />
              <h3>{title.title}</h3>
              <p className="muted">
                {title.watched}/{title.total ?? '?'}
                {!list && `, ${listNames[title.list].toLowerCase()}`}
              </p>
              {!!title.total && title.watched > 0 && <Bar value={title.watched / title.total} />}
            </Link>
          ))}
        </div>
      ) : (
        <p className="muted">В этом списке пока пусто.</p>
      )}
    </>
  )
}
