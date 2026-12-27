import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { api, onRoom, type RoomView } from './api'
import { newsOf, sameMedia, type Line } from './lib'
import { chooseLink, watchLink } from './links'
import { Icon, IconButton, useToast } from './ui'

const KEEP = 200

type RoomState = {
  room: RoomView | null
  lines: Line[]
  join: (name: string, code: string | null, title: string) => Promise<void>
  leave: () => void
}
const RoomContext = createContext<RoomState>({ room: null, lines: [], join: async () => {}, leave: () => {} })
export const useRoom = () => useContext(RoomContext)

/** Лобби живёт, пока открыта программа: по разделам можно ходить, не выходя из него. */
export function RoomProvider({ children }: { children: ReactNode }) {
  const [room, setRoom] = useState<RoomView | null>(null)
  const [lines, setLines] = useState<Line[]>([])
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
    setLines([])
  }

  const close = (reason: string) => {
    forget()
    // Иначе следующее лобби открылось бы сразу с выбором аниме.
    if (pathname + search === chooseLink) navigate('/together', { replace: true })
    toast(`Лобби закрылось: ${reason}`)
  }

  // Подписка одна, а страница и её адрес меняются.
  const handle = useRef({ show, close })
  useEffect(() => {
    handle.current = { show, close }
  })
  useEffect(() => {
    api.room().then((view) => {
      last.current = view
      setRoom(view)
    }, () => {})
    return onRoom((event) => {
      if (event.kind === 'state') handle.current.show(event.view)
      else if (event.kind === 'chat') add([{ from: event.from, name: event.name, text: event.text }])
      else handle.current.close(event.reason)
    })
  }, [add])

  const join = async (name: string, code: string | null, title: string) => {
    forget()
    const view = await api.joinRoom(name, code, title)
    // События могли прийти раньше ответа, и они свежее.
    if (!last.current) handle.current.show(view)
  }
  const leave = () => {
    void api.leaveRoom()
    forget()
  }
  return <RoomContext.Provider value={{ room, lines, join, leave }}>{children}</RoomContext.Provider>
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
