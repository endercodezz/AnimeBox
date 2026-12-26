import { useEffect, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, message, type Lobby, type Settings } from '../api'
import { useLoad } from '../lib'
import { watchLink } from '../links'
import { Chat, useRoom } from '../room'
import { Button, Failure, Line, Spinner, useToast } from '../ui'

/** Так часто обновляем список лобби, пока он на экране. */
const REFRESH = 5000

export function TogetherPage() {
  const { room } = useRoom()
  const { data, error, reload } = useLoad(api.settings, 'together')
  if (room) return <InRoom />
  if (error) return <Failure text={error} retry={reload} />
  if (!data) return <Spinner />
  return data.room_pass ? <Server key={data.room_pass} settings={data} changed={reload} /> : <NoServer connected={reload} />
}

function sentence(error: unknown) {
  const text = message(error)
  return text.charAt(0).toUpperCase() + text.slice(1)
}

function NoServer({ connected }: { connected: () => void }) {
  const toast = useToast()
  const [file, setFile] = useState('')
  const [picked, setPicked] = useState(false)
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  async function pick() {
    try {
      const content = await api.pickPass()
      if (content === null) return
      setFile(content)
      setPicked(true)
    } catch (error) {
      toast(sentence(error))
    }
  }
  async function connect() {
    setBusy(true)
    try {
      await api.openPass(file, password)
      connected()
    } catch (error) {
      toast(sentence(error))
    } finally {
      setBusy(false)
    }
  }
  return (
    <div className="settings">
      <h1>Смотреть вместе</h1>
      <p className="muted">Серия, пауза и перемотка общие для всех в лобби. Видео каждый смотрит через свой интернет.</p>
      <form
        className="panel"
        onSubmit={(event) => {
          event.preventDefault()
          void connect()
        }}
      >
        <Line title="Файл .animebox" note={picked ? 'Файл выбран, осталось ввести пароль' : 'Его выдаёт владелец сервера, один на всех друзей'}>
          <Button main={!file.trim()} disabled={busy} onClick={pick}>
            {picked ? 'Выбрать другой' : 'Выбрать файл'}
          </Button>
        </Line>
        {!picked && (
          <Line title="Или текст из него" note="Если прислали сообщением">
            <input value={file} placeholder="Набор символов из файла" spellCheck={false} autoComplete="off" onChange={(event) => setFile(event.target.value)} />
          </Line>
        )}
        {file.trim() && (
          <>
            <Line title="Пароль" note="Его знает владелец сервера. Нужен один раз">
              <input key={String(picked)} type="password" autoFocus={picked} autoComplete="off" value={password} placeholder="Пароль от файла" onChange={(event) => setPassword(event.target.value)} />
            </Line>
            <div className="panel-end">
              <Button main type="submit" disabled={busy || !password.trim()}>
                {busy ? 'Подключаемся…' : 'Подключиться'}
              </Button>
            </div>
          </>
        )}
      </form>
    </div>
  )
}

function Server({ settings, changed }: { settings: Settings; changed: () => void }) {
  const { join } = useRoom()
  const toast = useToast()
  const { data, error, reload } = useLoad(api.lobbies, settings.room_pass)
  const [name, setName] = useState(settings.room_name)
  const [title, setTitle] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    const timer = setInterval(reload, REFRESH)
    return () => clearInterval(timer)
  }, [reload])

  async function enter(code: string | null) {
    setBusy(true)
    try {
      await join(name.trim(), code, title)
    } catch (error) {
      toast(sentence(error))
      reload()
    } finally {
      setBusy(false)
    }
  }
  async function forget() {
    try {
      await api.saveSettings({ ...(await api.settings()), room_pass: '' })
      changed()
    } catch (error) {
      toast(sentence(error))
    }
  }

  return (
    <div className="settings">
      <div className="row spread">
        <div>
          <h1>Смотреть вместе</h1>
          <p className="muted">{error ? sentence(error) : data ? `Сервер ${data.address}` : 'Подключаемся…'}</p>
        </div>
        <Button onClick={forget}>Сменить сервер</Button>
      </div>
      <div className="panel">
        <Line title="Имя" note="Его увидят друзья">
          <input value={name} maxLength={24} placeholder="Гость" onChange={(event) => setName(event.target.value)} />
        </Line>
      </div>
      <div className="panel list">
        {data?.lobbies.map((lobby) => <LobbyRow key={lobby.code} lobby={lobby} disabled={busy || !!error} enter={() => enter(lobby.code)} />)}
        <form
          className="list-item"
          onSubmit={(event) => {
            event.preventDefault()
            void enter(null)
          }}
        >
          <input className="grow" value={title} maxLength={24} placeholder="Название нового лобби" aria-label="Название нового лобби" onChange={(event) => setTitle(event.target.value)} />
          <Button type="submit" main={!data?.lobbies.length} disabled={busy || !data || !!error}>
            Создать лобби
          </Button>
        </form>
      </div>
    </div>
  )
}

function LobbyRow({ lobby, disabled, enter }: { lobby: Lobby; disabled: boolean; enter: () => void }) {
  const { title, people, media } = lobby
  return (
    <div className="list-item">
      <div className="grow lobby">
        <b>{title}</b>
        <small className="muted">
          {people.join(', ') || 'Пока никого'}
          {media && ` · ${media.title}, серия ${media.number}`}
        </small>
      </div>
      <Button main disabled={disabled} onClick={enter}>
        Войти
      </Button>
    </div>
  )
}

function InRoom() {
  const { room, leave } = useRoom()
  const navigate = useNavigate()
  if (!room) return null
  const { media } = room.playback
  const host = room.host === room.me ? 'вы' : room.members.find(({ id }) => id === room.host)?.name
  return (
    <div className="together">
      <div>
        <h1>{room.title}</h1>
        <p className="muted">
          {room.online ? `На сервере ${room.server}, хост — ${host}` : 'Связь с лобби пропала, подключаемся…'}
        </p>
        <div className="row">
          <Button onClick={leave}>Выйти из лобби</Button>
        </div>
        <div className="panel">
          {media ? (
            <>
              <h2>{media.title}</h2>
              <p className="muted">
                Серия {media.number}, {media.voice}
              </p>
              <Button icon="play" onClick={() => navigate(watchLink(media.id, media.number, media.voice))}>
                Вернуться к серии
              </Button>
            </>
          ) : (
            <>
              <h2>Выберите, что смотреть</h2>
              <p className="muted">Включите любую серию, и она откроется у всех.</p>
              <Button icon="search" onClick={() => navigate('/search')}>
                Найти аниме
              </Button>
            </>
          )}
        </div>
      </div>
      <Chat />
    </div>
  )
}
