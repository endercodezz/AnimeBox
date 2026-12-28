import { useEffect, useRef, useState } from 'react'
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom'
import { api, savedPoster, type Lobby, type Settings } from '../api'
import { useJobs } from '../jobs'
import { finished, matches, mergeResults, nextEpisode, plural, sentence, useLoad } from '../lib'
import { chooseLink, watchLink } from '../links'
import { NearbyLobbies } from '../nearby'
import { Chat, useRoom, useSaving } from '../room'
import { Button, Failure, Icon, IconButton, Line, Poster, Select, Spinner, Top, useToast } from '../ui'

/** Так часто обновляем список лобби, пока он на экране. */
const REFRESH = 5000

export function TogetherPage() {
  const { room } = useRoom()
  const { data, error, reload } = useLoad(api.settings, 'together')
  const navigate = useNavigate()
  const { state } = useLocation()
  // Файл, который бросили в окно.
  const dropped: string = state?.file ?? ''
  const [changing, setChanging] = useState(false)
  // Настройки до подключения. Форму закрываем, когда придут новые: иначе она мелькнула бы пустой.
  const [before, setBefore] = useState<Settings | null>(null)
  const close = () => {
    setBefore(null)
    setChanging(false)
    navigate('/together', { replace: true, state: null })
  }
  useEffect(() => {
    if (before && data && data !== before) close()
  })
  if (room) return <InRoom />
  if (error) return <Failure text={error} retry={reload} />
  if (!data) return <Spinner />
  if (!changing && !dropped) return <Lobbies settings={data} connect={() => setChanging(true)} />
  return (
    <Connect
      key={dropped}
      dropped={dropped}
      other={!!data.room_pass}
      cancel={close}
      connected={() => {
        setBefore(data)
        reload()
      }}
    />
  )
}

/** Прежний сервер остаётся, пока новый не подключится. */
function Connect({ dropped, other, cancel, connected }: { dropped: string; other: boolean; cancel: () => void; connected: () => void }) {
  const toast = useToast()
  const [file, setFile] = useState(dropped)
  const [picked, setPicked] = useState(!!dropped)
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
      <div className="row spread">
        <h1>{other ? 'Другой сервер' : 'Сервер для лобби'}</h1>
        <Button disabled={busy} onClick={cancel}>
          {other ? 'Оставить прежний' : 'Назад'}
        </Button>
      </div>
      <p className="muted">Через него смотрят вместе те, кто далеко друг от друга. Видео каждый берёт через свой интернет.</p>
      <form
        className="panel"
        onSubmit={(event) => {
          event.preventDefault()
          void connect()
        }}
      >
        <button type="button" className="pass-file" data-picked={picked} disabled={busy} onClick={pick}>
          <Icon name={picked ? 'check' : 'file'} size={32} />
          <b>{picked ? 'Файл выбран' : 'Перетащите сюда файл .animebox'}</b>
          <small className="muted">{picked ? 'Нажмите, чтобы выбрать другой' : 'Или нажмите, чтобы выбрать. Его выдаёт владелец сервера'}</small>
        </button>
        {!picked && (
          <Line title="Или текст из него" note="Если прислали сообщением">
            <input value={file} placeholder="Набор символов из файла" spellCheck={false} autoComplete="off" onChange={(event) => setFile(event.target.value)} />
          </Line>
        )}
        {file.trim() && (
          <>
            <Line title="Пароль" note="Нужен один раз, дальше программа помнит сервер сама">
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

/** Два способа смотреть вместе: рядом, без интернета, и через сервер, если друг далеко. */
function Lobbies({ settings, connect }: { settings: Settings; connect: () => void }) {
  const toast = useToast()
  const [name, setName] = useState(settings.room_name)
  const field = useRef<HTMLInputElement>(null)
  // В списке лобби рядом нет ничего, кроме имени: без него друг не поймёт, куда входить.
  const named = () => {
    if (name.trim()) return name.trim()
    field.current?.focus()
    toast('Напишите своё имя: по нему вас узнают')
    return null
  }
  return (
    <>
      <Top title="Смотреть вместе" note="Серия, пауза, перемотка и чат общие для всех в лобби">
        <label className="field">
          <span>Ваше имя</span>
          <input ref={field} value={name} maxLength={24} placeholder="Как вас зовут" onChange={(event) => setName(event.target.value)} />
        </label>
      </Top>
      <NearbyLobbies named={named} />
      {settings.room_pass ? (
        <Server key={settings.room_pass} pass={settings.room_pass} name={name} change={connect} />
      ) : (
        <section className="place">
          <header>
            <h2>Через интернет</h2>
            <p className="muted">Когда друг далеко. Нужен файл .animebox от владельца сервера</p>
          </header>
          <Button icon="globe" onClick={connect}>
            Подключить сервер
          </Button>
        </section>
      )}
    </>
  )
}

function Server({ pass, name, change }: { pass: string; name: string; change: () => void }) {
  const { join } = useRoom()
  const toast = useToast()
  const [answers, setAnswers] = useState(0)
  const { data, error, reload } = useLoad(() => api.lobbies().finally(() => setAnswers((count) => count + 1)), pass)
  const [title, setTitle] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    // Ждём ответа: новый запрос отменил бы прежний, и на медленной сети список не появился бы никогда.
    if (!answers) return
    const timer = setTimeout(reload, REFRESH)
    return () => clearTimeout(timer)
  }, [answers, reload])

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

  return (
    <section className="place">
      <header>
        <h2>Через интернет</h2>
        <p className="muted">{error ? sentence(error) : data ? `Сервер ${data.address}` : 'Подключаемся…'}</p>
        <Button onClick={change}>Сменить сервер</Button>
      </header>
      <div className="lobbies">
        {data?.lobbies.map((lobby) => <LobbyCard key={lobby.code} lobby={lobby} disabled={busy || !!error} enter={() => enter(lobby.code)} />)}
        <form
          className="panel lobby"
          onSubmit={(event) => {
            event.preventDefault()
            void enter(null)
          }}
        >
          <h3>Новое лобби</h3>
          <p className="muted">Его увидят все, у кого есть этот сервер.</p>
          <div className="lobby-end">
            <input value={title} maxLength={24} placeholder="Название" aria-label="Название нового лобби" onChange={(event) => setTitle(event.target.value)} />
            <Button type="submit" disabled={busy || !data || !!error}>
              Создать
            </Button>
          </div>
        </form>
      </div>
    </section>
  )
}

function LobbyCard({ lobby, disabled, enter }: { lobby: Lobby; disabled: boolean; enter: () => void }) {
  const { title, people, media } = lobby
  return (
    <section className="panel lobby">
      <h3>{title}</h3>
      <p className="muted">{media ? `${media.title}, серия ${media.number}` : 'Ещё выбирают, что смотреть'}</p>
      <div className="lobby-end">
        <span className="lobby-people">
          <Icon name="people" /> {people.join(', ') || 'Пока никого'}
        </span>
        <Button main disabled={disabled} onClick={enter}>
          Войти
        </Button>
      </div>
    </section>
  )
}

function InRoom() {
  const { room, near, leave } = useRoom()
  const navigate = useNavigate()
  const [params] = useSearchParams()
  // Аниме, которое выбрали здесь, но ещё не включили.
  const [picked, setPicked] = useState<Choice | null>(null)
  if (!room) return null
  const { media } = room.playback
  const choosing = near !== 'guest' && !picked && (!media || params.has('choose'))
  const host = room.host === room.me ? 'вы' : room.members.find(({ id }) => id === room.host)?.name
  const alone = room.members.length === 1
  const about = {
    host: alone ? 'Друг увидит его в разделе «Вместе», если он в одной сети с вами' : `В лобби ${plural(room.members.length, 'человек', 'человека', 'человек')}`,
    guest: 'Серия идёт с компьютера хозяина, интернет не нужен',
    server: `Сервер ${room.server}, хост: ${host}`,
  }[near ?? 'server']
  return (
    <div className="together">
      <div>
        <div className="row spread">
          <div>
            <h1>{near === 'host' ? 'Ваше лобби' : near ? `Лобби: ${room.title}` : room.title}</h1>
            <p className="muted">{room.online ? about : 'Связь с лобби пропала, подключаемся…'}</p>
            {near === 'host' && alone && navigator.userAgent.includes('Windows') && <p className="muted">Если Windows спросит о доступе к сети, разрешите. Иначе друг вас не найдёт.</p>}
          </div>
          <Button
            onClick={() => {
              leave()
              navigate('/together', { replace: true })
            }}
          >
            {near === 'host' ? 'Закрыть лобби' : 'Выйти из лобби'}
          </Button>
        </div>
        {picked ? (
          <Program key={picked.id} {...picked} back={() => setPicked(null)} />
        ) : (
          media && (
            <Program key={media.id} id={media.id} title={media.title} now={media}>
              {!choosing && near !== 'guest' && (
                <Button icon="swap" onClick={() => navigate(chooseLink, { replace: true })}>
                  Сменить аниме
                </Button>
              )}
            </Program>
          )
        )}
        {near === 'guest' && !media && (
          <section className="panel">
            <h2>Выбираем, что смотреть</h2>
            <p className="muted">Серию включит {host}. Она откроется у вас сама.</p>
          </section>
        )}
        {choosing && near && <SavedChooser pick={setPicked} close={media ? () => navigate('/together', { replace: true }) : undefined} />}
        {choosing && !near && <Chooser pick={setPicked} close={media ? () => navigate('/together', { replace: true }) : undefined} />}
      </div>
      <Chat />
    </div>
  )
}

type Choice = { id: string; title: string }

/** Аниме и его серии. Нажатая серия включается у всех. */
function Program({ id, title, now, back, children }: Choice & { now?: { number: number; voice: string }; back?: () => void; children?: React.ReactNode }) {
  const navigate = useNavigate()
  const { near } = useRoom()
  const { data, error, reload } = useLoad(async () => {
    if (!near) return api.title(id)
    const shared = await api.shared(id)
    return { ...shared, poster: savedPoster(shared) }
  }, id)
  const list = data?.episodes ?? []
  const saving = useSaving(id, list)
  const { libraryTurn } = useJobs()
  // Серия сохранилась: обновляем отметки.
  useEffect(() => {
    if (libraryTurn && near === 'guest') reload()
  }, [libraryTurn, near, reload])
  const number = now?.number ?? nextEpisode(list)?.number
  const voices = useLoad(async () => (near || number === undefined ? [] : api.voices(id, number)), `${id}#${number}`)
  const [chosen, setChosen] = useState<string | null>(null)
  const voice = now?.voice ?? chosen
  const place = list.findIndex((episode) => episode.number === number)
  const [previous, next] = [list[place - 1], place < 0 ? undefined : list[place + 1]]
  const play = (number: number, voice: string | null) => {
    // «Назад» из плеера ведёт в лобби, а не к выбору аниме.
    navigate('/together', { replace: true })
    navigate(watchLink(id, number, near ? null : voice))
  }
  return (
    <section className="panel program">
      <div className="program-top">
        <Poster src={data?.poster ?? null} title={title} />
        <div>
          <h2>{title}</h2>
          <p className="muted">{now ? `Сейчас серия ${[now.number, now.voice].filter(Boolean).join(', ')}` : 'Выберите серию, она включится у всех'}</p>
          <div className="row">
            {number !== undefined && (
              <Button main icon="play" onClick={() => play(number, voice)}>
                {now ? 'Смотреть' : `Включить серию ${number}`}
              </Button>
            )}
            {now && (
              <>
                <IconButton icon="previous" label="Включить всем предыдущую серию" disabled={!previous} onClick={() => play(previous.number, voice)} />
                <IconButton icon="next" label="Включить всем следующую серию" disabled={!next} onClick={() => play(next!.number, voice)} />
              </>
            )}
            {!!voices.data?.length && (
              <Select
                label="Озвучка"
                icon="voice"
                placeholder={voice ?? 'Озвучка'}
                value={voice ?? voices.data[0].name}
                onChange={(name) => (now ? play(now.number, name) : setChosen(name))}
                options={voices.data.map(({ name }) => ({ value: name, name }))}
              />
            )}
            {saving.can && number !== undefined && data && (
              <Button icon={saving.state(number) === 'saved' ? 'check' : 'download'} disabled={saving.state(number) !== 'none'} onClick={() => saving.save([number])}>
                {{ saved: `Серия ${number} сохранена`, coming: `Сохраняем серию ${number}`, none: 'Сохранить себе' }[saving.state(number)]}
              </Button>
            )}
            {saving.can && list.length > 1 && saving.missing.length > 0 && <Button onClick={() => saving.save(saving.missing)}>Сохранить все</Button>}
            {back && <Button onClick={back}>Назад</Button>}
            {children}
          </div>
          {saving.can && saving.busy && <p className="muted">Серии идут с компьютера хозяина. Пока они сохраняются, лобби у него должно быть открыто.</p>}
        </div>
      </div>
      {error && (
        <p className="muted first-up">
          Список серий не загрузился: {error}.{' '}
          <button type="button" className="link" onClick={reload}>
            Повторить
          </button>
        </p>
      )}
      {!data && !error && <p className="muted">Загружаем серии…</p>}
      {data && !list.length && <p className="muted">Серий пока нет.</p>}
      {list.length > 0 && (
        <div className="episodes">
          {list.map((episode) => (
            <button
              key={episode.number}
              type="button"
              className="episode"
              data-watched={finished(episode)}
              aria-label={`Серия ${episode.number}`}
              aria-pressed={episode.number === now?.number}
              onClick={() => play(episode.number, voice)}
            >
              {episode.number}
            </button>
          ))}
        </div>
      )}
    </section>
  )
}

/** Рядом смотрят только скачанное: библиотека хозяина. */
function SavedChooser({ pick, close }: { pick: (choice: Choice) => void; close?: () => void }) {
  const { data, error, reload } = useLoad(api.library, 'saved')
  const [text, setText] = useState('')
  const saved = data?.filter(({ episodes }) => episodes.some((episode) => episode.available))
  const shown = saved?.filter(({ title }) => matches(title, text))
  return (
    <section className="panel chooser">
      <div className="row spread">
        <h2>Что смотрим?</h2>
        {!!saved && saved.length > 6 && <input value={text} placeholder="Название" aria-label="Найти в скачанном" onChange={(event) => setText(event.target.value)} />}
        {close && <IconButton icon="close" label="Закрыть выбор" onClick={close} />}
      </div>
      {error ? (
        <p className="muted first-up">
          {error}.{' '}
          <button type="button" className="link" onClick={reload}>
            Повторить
          </button>
        </p>
      ) : !shown ? (
        <p className="muted">Загружаем…</p>
      ) : !shown.length ? (
        <p className="muted">{text ? 'Такого среди скачанного нет.' : 'Скачанных серий пока нет, а рядом можно смотреть только их. Скачайте серии заранее, пока есть интернет.'}</p>
      ) : (
        <div className="grid">
          {shown.map((title) => (
            <button key={title.id} type="button" className="card" onClick={() => pick({ id: title.id, title: title.title })}>
              <Poster src={savedPoster(title)} title={title.title} />
              <h3>{title.title}</h3>
              <small className="muted">{plural(title.episodes.filter((episode) => episode.available).length, 'серия', 'серии', 'серий')}</small>
            </button>
          ))}
        </div>
      )}
    </section>
  )
}

/** Недавнее и списки под рукой, остальное через поиск. Лобби при этом остаётся на экране. */
function Chooser({ pick, close }: { pick: (choice: Choice) => void; close?: () => void }) {
  const [text, setText] = useState('')
  const [query, setQuery] = useState('')
  const box = useRef<HTMLElement>(null)
  useEffect(() => {
    box.current?.scrollIntoView({ block: 'nearest' })
  }, [])
  const { data, error, reload } = useLoad(() => (query ? found(query) : familiar()), query)
  return (
    <section ref={box} className="panel chooser">
      <div className="row spread">
        <h2>Что смотрим?</h2>
        {close && <IconButton icon="close" label="Закрыть выбор" onClick={close} />}
      </div>
      <form
        className="row"
        role="search"
        onSubmit={(event) => {
          event.preventDefault()
          setQuery(text.trim())
        }}
      >
        <input
          className="grow"
          autoFocus
          value={text}
          placeholder="Название аниме"
          aria-label="Название аниме"
          onChange={(event) => {
            setText(event.target.value)
            if (!event.target.value.trim()) setQuery('')
          }}
        />
        <Button type="submit" icon="search" disabled={!text.trim()}>
          Найти
        </Button>
      </form>
      {error ? (
        <p className="muted first-up">
          {error}.{' '}
          <button type="button" className="link" onClick={reload}>
            Повторить
          </button>
        </p>
      ) : !data ? (
        <p className="muted">{query ? 'Ищем на всех сайтах…' : 'Загружаем…'}</p>
      ) : !data.length ? (
        <p className="muted">{query ? 'Ничего не нашлось. Попробуйте другое написание.' : 'Найдите аниме по названию.'}</p>
      ) : (
        <div className="grid">
          {data.map(({ id, title, poster, note }) => (
            <button key={id} type="button" className="card" onClick={() => pick({ id, title })}>
              <Poster src={poster} title={title} />
              <h3>{title}</h3>
              <small className="muted">{note}</small>
            </button>
          ))}
        </div>
      )}
    </section>
  )
}

type Offer = Choice & { poster: string | null; note: string }

async function found(query: string): Promise<Offer[]> {
  const results = await api.search(query)
  const cards = mergeResults(results)
  const failed = results.filter((source) => source.error).map((source) => source.label)
  if (!cards.length && failed.length) throw new Error(`ничего не нашлось, но не ответили ${failed.join(', ')}`)
  return cards.map(({ id, title, poster, year, sources }) => ({ id, title, poster, note: [year, sources[0].label].filter(Boolean).join(', ') }))
}

async function familiar(): Promise<Offer[]> {
  const [history, lists] = await Promise.all([api.history(), api.lists()])
  const recent = history.map(({ id, title, poster, number }) => ({ id, title, poster, note: `Серия ${number}` }))
  const saved = lists
    .filter(({ list }) => list === 'watching' || list === 'planned')
    .map(({ id, title, poster, list }) => ({ id, title, poster, note: list === 'watching' ? 'Смотрю' : 'Буду смотреть' }))
  return [...recent, ...saved.filter(({ id }) => !recent.some((item) => item.id === id))].slice(0, 18)
}
