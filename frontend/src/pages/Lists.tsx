import { useState } from 'react'
import { api, type List, type ListedTitle } from '../api'
import { listNames, matches, plural, useLoad } from '../lib'
import { titleLink } from '../links'
import { Bar, Card, Empty, Failure, Select, Spinner, Tabs, Top } from '../ui'

const saved = () => {
  const name = sessionStorage.getItem('list')
  return name && name in listNames ? (name as List) : null
}

const left = (title: ListedTitle) => (title.total && title.watched < title.total ? title.total - title.watched : Infinity)
const orders = {
  recent: { name: 'Сначала новые', compare: () => 0 },
  title: { name: 'По названию', compare: (a: ListedTitle, b: ListedTitle) => a.title.localeCompare(b.title, 'ru') },
  left: { name: 'Почти досмотрено', compare: (a: ListedTitle, b: ListedTitle) => (left(a) === left(b) ? 0 : left(a) - left(b)) },
}
type Order = keyof typeof orders

export function ListsPage() {
  const { data, error, reload } = useLoad(api.lists, 'lists')
  // Возвращаясь с тайтла, попадаем в тот же список.
  const [list, setList] = useState<List | null>(saved)
  const [filter, setFilter] = useState('')
  const [order, setOrder] = useState<Order>('recent')
  // Списки приходят от недавних к старым, поэтому для «Сначала новые» порядок не трогаем.
  const shown = (data ?? []).filter((title) => (!list || title.list === list) && matches(title.title, filter)).sort(orders[order].compare)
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
      <Top title="Мои списки" note={plural(data.length, 'аниме', 'аниме', 'аниме')}>
        <input value={filter} placeholder="Название" aria-label="Найти в списках" onChange={(e) => setFilter(e.target.value)} />
        <Select label="Порядок" value={order} onChange={setOrder} options={(Object.keys(orders) as Order[]).map((value) => ({ value, name: orders[value].name }))} />
      </Top>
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
            <Card key={title.id} to={titleLink(title.id)} poster={title.poster} title={title.title}>
              <p className="muted">
                {title.watched}/{title.total ?? '?'}
                {!list && `, ${listNames[title.list].toLowerCase()}`}
              </p>
              {!!title.total && title.watched > 0 && <Bar value={title.watched / title.total} />}
            </Card>
          ))}
        </div>
      ) : (
        <p className="muted">{filter.trim() ? 'Ничего не подошло. Измените название или выберите другой список.' : 'В этом списке пока пусто.'}</p>
      )}
    </>
  )
}
