import { useEffect, useState } from 'react'
import { api, onKnock, type Nearby } from './api'
import { perform, useAgent } from './agent'
import { sentence } from './lib'
import { useRoom } from './room'
import { Button, Icon, useToast } from './ui'

/** Так часто ищем лобби рядом, пока раздел «Вместе» на экране. */
const REFRESH = 2000

/** Лобби в этой же сети: интернет не нужен, серия идёт с компьютера хозяина. */
export function NearbyLobbies({ named }: { named: () => string | null }) {
  const { createNearby, enterNearby } = useRoom()
  const toast = useToast()
  const [found, setFound] = useState<Nearby | null>(null)
  // Лобби, куда просимся, или `new`, пока создаём своё.
  const [busy, setBusy] = useState<string | null>(null)

  useEffect(() => {
    let actual = true
    let timer: ReturnType<typeof setTimeout>
    let misses = 0
    const look = async () => {
      // Обычный вопрос проходит не через каждый роутер. Не ответил никто — изредка ищем старательнее.
      const nearby = await api.nearby(misses % 12 === 2).catch(() => null)
      if (!actual) return
      if (nearby) setFound(nearby)
      misses = nearby?.lobbies.length ? 0 : misses + 1
      timer = setTimeout(look, REFRESH)
    }
    void look()
    return () => {
      actual = false
      clearTimeout(timer)
      // Ушли из раздела, не дождавшись хозяина.
      void api.cancelNearby()
    }
  }, [])

  async function run(what: string, act: (name: string) => Promise<void>) {
    const name = named()
    if (!name) return
    setBusy(what)
    try {
      await act(name)
    } catch (error) {
      toast(sentence(error))
    } finally {
      setBusy(null)
    }
  }

  const status = !found ? 'Ищем лобби рядом…' : !found.online ? 'Нет сети. Подключитесь к Wi-Fi или раздайте его с телефона, интернет не понадобится' : found.lobbies.length ? 'В одной сети с вами' : 'Пока никого. Лобби друга появится здесь само, если вы в одной сети'
  return (
    <section className="place">
      <header>
        <h2>Рядом</h2>
        <p className="muted" role="status">
          {status}
        </p>
      </header>
      <div className="lobbies">
        {found?.lobbies.map(({ id, name }) => (
          <section key={id} className="panel lobby">
            <h3>{name}</h3>
            <p className="muted">{busy === id ? 'Ждём, пока вас впустят…' : 'Зовёт смотреть вместе'}</p>
            <div className="lobby-end">
              <span className="lobby-people">
                <Icon name="people" /> Без интернета
              </span>
              {busy === id ? <Button onClick={() => void api.cancelNearby()}>Отмена</Button> : (
                <Button main disabled={busy !== null} onClick={() => run(id, (name) => enterNearby(id, name))}>
                  Войти
                </Button>
              )}
            </div>
          </section>
        ))}
        <section className="panel lobby">
          <h3>Своё лобби</h3>
          <p className="muted">Друзья рядом увидят его сами. Скачанные серии пойдут с вашего компьютера, интернет не нужен никому.</p>
          <div className="lobby-end">
            <Button main={!found?.lobbies.length} disabled={busy !== null} onClick={() => run('new', createNearby)}>
              {busy === 'new' ? 'Создаём…' : 'Создать'}
            </Button>
          </div>
        </section>
      </div>
    </section>
  )
}

/** Кто-то просится к нам. Видно в любом разделе и поверх серии. */
export function Knocks() {
  const [waiting, setWaiting] = useState<{ id: number; name: string }[]>([])
  useEffect(
    () =>
      onKnock((knock) =>
        setWaiting((old) => {
          const others = old.filter(({ id }) => id !== knock.id)
          return knock.kind === 'here' ? [...others, knock] : others
        }),
      ),
    [],
  )
  const answer = (guest: number, allow: boolean) => {
    void api.answerKnock(guest, allow)
    setWaiting((old) => old.filter(({ id }) => id !== guest))
  }
  useAgent({
    lobby: async () => ({ ...((await perform('room', null)) as object), knocks: waiting.map(({ id, name }) => ({ id, name })) }),
    answerKnock: ({ id, allow }: { id: number; allow: boolean }) => {
      if (!waiting.some((guest) => guest.id === id)) throw new Error('Этот гость уже не ждёт')
      answer(id, allow)
    },
  })
  const first = waiting[0]
  if (!first) return null
  return (
    <div key={first.id} className="knock" role="alertdialog" aria-label={`${first.name} хочет войти`}>
      <Icon name="people" />
      <span>
        <b>{first.name}</b> хочет войти
      </span>
      <Button main onClick={() => answer(first.id, true)}>
        Пустить
      </Button>
      <Button onClick={() => answer(first.id, false)}>Нет</Button>
    </div>
  )
}
