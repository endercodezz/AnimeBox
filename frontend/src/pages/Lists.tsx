import { useState } from 'react'
import { Link } from 'react-router-dom'
import { api, type List } from '../api'
import { listNames, useLoad } from '../lib'
import { titleLink } from '../links'
import { Bar, Empty, Failure, Poster, Spinner, Tabs } from '../ui'

const saved = () => {
  const name = sessionStorage.getItem('list')
  return name && name in listNames ? (name as List) : null
}

export function ListsPage() {
  const { data, error, reload } = useLoad(api.lists, 'lists')
  // Возвращаясь с тайтла, попадаем в тот же список.
  const [list, setList] = useState<List | null>(saved)
  const shown = data?.filter((title) => !list || title.list === list) ?? []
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
  return (
    <>
      <h1>Мои списки</h1>
      <Tabs
        label="Список"
        value={list}
        onChange={choose}
        options={[
          { value: null, name: 'Все', count: data.length },
          ...(Object.keys(listNames) as List[]).map((value) => ({ value, name: listNames[value], count: data.filter((title) => title.list === value).length })),
        ]}
      />
      {shown.length ? (
        <div className="grid" key={list}>
          {shown.map((title) => (
            <Link key={title.id} className="card" to={titleLink(title.id)}>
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
