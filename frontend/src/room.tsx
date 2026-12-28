import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { api, onRoom, type Role, type RoomView } from './api'
import { useAgent } from './agent'
import { useJobs } from './jobs'
import { episodes, isWaiting, newsOf, sameMedia, sentence, type Line } from './lib'
import { chooseLink, watchLink } from './links'
import { Icon, IconButton, useToast } from './ui'

const KEEP = 200

type RoomState = {
  room: RoomView | null
  /** Кто мы, если лобби рядом. `null` — оно на сервере. */
  near: Role | null
  lines: Line[]
  join: (name: string, code: string | null, title: string) => Promise<void>
  createNearby: (name: string) => Promise<void>
  enterNearby: (id: string, name: string) => Promise<void>
  leave: () => void
}
const RoomContext = createContext<RoomState>({ room: null, near: null, lines: [], join: async () => {}, createNearby: async () => {}, enterNearby: async () => {}, leave: () => {} })
export const useRoom = () => useContext(RoomContext)

/** Лобби живёт, пока открыта программа: по разделам можно ходить, не выходя из него. */
export function RoomProvider({ children }: { children: ReactNode }) {
  const [room, setRoom] = useState<RoomView | null>(null)
  const [lines, setLines] = useState<Line[]>([])
  const [near, setNear] = useState<Role | null>(null)
  // Чем станет `near` после входа: серия может включиться раньше, чем вход ответит.
  const joining = useRef<Role | null>(null)
  const last = useRef<RoomView | null>(null)
  const count = useRef(0)
  const { pathname, search } = useLocation()
  const navigate = useNavigate()
  const toast = useToast()

  const add = useCallback((news: Omit<Line, 'key'>[]) => {
    if (news.length) setLines((old) => [...old, ...news.map((line) => ({ ...line, key: ++count.current }))].slice(-KEEP))
  }, [])

  const show = (view: RoomView) => {
    const old = last.current
    last.current = view
    setRoom(view)
    if (!old) setNear(joining.current)
    add(newsOf(old, view))
    const { media, by } = view.playback
    // Свою серию мы уже открыли сами.
    if (!media || sameMedia(media, old?.playback.media) || by === view.me) return
    // Выбирает другое аниме: из выбора не выдёргиваем, а остальных не держим.
    if (pathname + search === chooseLink) return void api.skipMedia()
    const link = watchLink(media.id, media.number, media.voice)
    if (link !== pathname + search) navigate(link, { replace: pathname.startsWith('/watch/') })
  }
  const forget = () => {
    last.current = null
    setRoom(null)
    setNear(null)
    setLines([])
  }

  const close = (reason: string) => {
    forget()
    // Иначе следующее лобби открылось бы сразу с выбором аниме.
    // Серия гостя лежала у хозяина: дальше её взять неоткуда.
    const guest = near === 'guest'
    if (pathname + search === chooseLink || (guest && pathname.startsWith('/watch/'))) navigate('/together', { replace: true })
    toast(guest ? 'Хозяин закрыл лобби' : `Лобби закрылось: ${reason}`)
  }

  // Подписка одна, а страница и её адрес меняются.
  const handle = useRef({ show, close })
  useEffect(() => {
    handle.current = { show, close }
  })
  useEffect(() => {
    Promise.all([api.room(), api.nearbyRole()]).then(([view, role]) => {
      last.current = view
      setRoom(view)
      setNear(role)
    }, () => {})
    return onRoom((event) => {
      if (event.kind === 'state') handle.current.show(event.view)
      else if (event.kind === 'chat') add([{ from: event.from, name: event.name, text: event.text }])
      else handle.current.close(event.reason)
    })
  }, [add])

  const enter = async (role: Role | null, ask: () => Promise<RoomView | null>) => {
    forget()
    joining.current = role
    const view = await ask()
    // События могли прийти раньше ответа, и они свежее.
    if (view && !last.current) handle.current.show(view)
  }
  const join = (name: string, code: string | null, title: string) => enter(null, () => api.joinRoom(name, code, title))
  const createNearby = (name: string) => enter('host', () => api.hostNearby(name))
  const enterNearby = (id: string, name: string) => enter('guest', () => api.enterNearby(id, name))
  const leave = () => {
    void api.leaveRoom()
    forget()
  }
  // Серия, которая играет не в лобби, закрывается: войти можно только из раздела «Вместе».
  const fromAgent = async (act: () => Promise<void>) => {
    if (pathname.startsWith('/watch/')) navigate('/together', { replace: true })
    // Человек входит, только когда он не в лобби. Без выхода прежнее лобби рядом осталось бы открытым.
    if (room) await api.leaveRoom()
    await act()
    if (!last.current) throw new Error('Войти не вышло: ждать хозяина перестали')
  }
  useAgent({
    room: () => ({ room, near, chat: lines.map(({ from, name, text }) => ({ from, name, text })) }),
    join: ({ name, code, title }: { name: string; code: string | null; title: string }) => fromAgent(() => join(name, code, title)),
    hostNearby: ({ name }: { name: string }) => fromAgent(() => createNearby(name)),
    enterNearby: ({ id, name }: { id: string; name: string }) => fromAgent(() => enterNearby(id, name)),
    leave: () => {
      if (!room) return
      if (near === 'guest' && pathname.startsWith('/watch/')) navigate('/together', { replace: true })
      leave()
    },
    say: (text: string) => {
      if (!room?.online) throw new Error('Сейчас мы не в лобби')
      return api.say(text)
    },
  })
  return <RoomContext.Provider value={{ room, near, lines, join, createNearby, enterNearby, leave }}>{children}</RoomContext.Provider>
}

/** «Сохранить себе»: гость забирает серии хозяина в свою библиотеку. */
export function useSaving(id: string, list: { number: number; downloaded?: boolean }[]) {
  const { near } = useRoom()
  const { jobs } = useJobs()
  const toast = useToast()
  const coming = (number: number) => jobs.some((job) => job.title_id === id && job.number === number && isWaiting(job))
  const save = (numbers: number[]) =>
    api.saveNearby(id, numbers).then(
      (added) => toast(added ? `Сохраняем: ${episodes(added)}. Ход виден в «Загрузках»` : 'Эти серии уже сохранены или стоят в очереди'),
      (error) => toast(sentence(error)),
    )
  return {
    /** Сохранять можно только у гостя: у хозяина серии и так на диске. */
    can: near === 'guest',
    state: (number: number) => (list.find((episode) => episode.number === number)?.downloaded ? 'saved' : coming(number) ? 'coming' : 'none'),
    missing: list.filter(({ number, downloaded }) => !downloaded && !coming(number)).map(({ number }) => number),
    busy: list.some(({ number, downloaded }) => !downloaded && coming(number)),
    save,
  }
}

export function Chat({ close }: { close?: () => void }) {
  const { room, lines } = useRoom()
  const [text, setText] = useState('')
  const end = useRef<HTMLDivElement>(null)
  useEffect(() => {
    // В новых Chromium прокрутка возвращает Promise, а React ждёт отсюда только функцию.
    end.current?.scrollIntoView({ block: 'nearest' })
  }, [lines])
  return (
    <section className="chat" aria-label="Чат лобби">
      <header>
        <b>{room?.members.map((member) => member.name).join(', ')}</b>
        {close && <IconButton icon="close" label="Закрыть чат" onClick={close} />}
      </header>
      <div className="chat-lines" role="log">
        {!lines.length && <p className="muted">Напишите что-нибудь. Чат зашифрован: его видят только те, кто сейчас в лобби.</p>}
        {lines.map(({ key, from, name, text }) =>
          from === null ? (
            <small key={key} className="muted">
              {text}
            </small>
          ) : (
            <p key={key} data-mine={from === room?.me}>
              {from !== room?.me && <b>{name}</b>}
              {text}
            </p>
          ),
        )}
        <div ref={end} />
      </div>
      <form
        onSubmit={(event) => {
          event.preventDefault()
          if (!text.trim() || !room?.online) return
          void api.say(text)
          setText('')
        }}
      >
        <input value={text} maxLength={500} placeholder={room?.online ? 'Сообщение' : 'Подключаемся…'} aria-label="Сообщение" onChange={(event) => setText(event.target.value)} />
        <button type="submit" className="icon-button" aria-label="Отправить" disabled={!text.trim() || !room?.online}>
          <Icon name="send" />
        </button>
      </form>
    </section>
  )
}
