import { useCallback, useEffect, useRef, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { useAgent } from '../agent'
import { api, message, onPlayer, toggleFullscreen, type Playable, type PlayerEvent, type Settings, type Track, type Voice } from '../api'
import { clock, finished, useLoad, type Loaded } from '../lib'
import { chooseLink, watchLink } from '../links'
import { useJobs } from '../jobs'
import { Chat, useRoom, useSaving } from '../room'
import { Button, Icon, IconButton, Select, Spinner, Tabs, type Option } from '../ui'

const ATTEMPTS = 3
const speeds = [0.75, 1, 1.25, 1.5, 2].map((value) => ({ value, name: `${String(value).replace('.', ',')}×` }))

function Choice<T extends string | number>({ name, ...rest }: { name: string; value: T; options: Option<T>[]; onChange: (value: T) => void }) {
  return (
    <div className="choice">
      <b>{name}</b>
      <Tabs label={name} {...rest} />
    </div>
  )
}

const short = (episode: { number: number; position: number; duration: number; watched: boolean; downloaded?: boolean }) => ({ number: episode.number, watched: finished(episode), downloaded: episode.downloaded })

type About = { title: string; episodes: { number: number; watched: boolean; downloaded?: boolean }[] }

/** Название и серии. Без сети берём их из библиотеки, а в уже известном списке `known` меняем только отметки. */
async function about(id: string, known: About | null, near: boolean): Promise<About> {
  if (near) {
    const { title, episodes } = await api.shared(id)
    return { title, episodes: episodes.map(short) }
  }
  try {
    const title = await api.title(id)
    return { title: title.title, episodes: title.episodes.map(short) }
  } catch (error) {
    const saved = (await api.library()).find((title) => title.id === id)
    if (!saved) throw error
    const episodes = saved.episodes.filter((e) => e.available).map(short)
    if (known) return { ...known, episodes: known.episodes.map((old) => episodes.find(({ number }) => number === old.number) ?? old) }
    return { title: saved.title, episodes }
  }
}

export function WatchPage() {
  const params = useParams()
  const [search] = useSearchParams()
  const id = params.id!
  const number = Number(params.number)
  const voice = search.get('voice')
  const navigate = useNavigate()

  const { room, near, lines } = useRoom()
  const info: Loaded<About> = useLoad(() => about(id, info.data, !!near), `${id}#${near}`)
  const [voices, setVoices] = useState<Voice[]>([])
  const [quality, setQuality] = useState<number | null>(null)
  const [tracks, setTracks] = useState<{ audio: Track[]; subtitles: Track[] }>({ audio: [], subtitles: [] })
  const [settings, setSettings] = useState<Settings | null>(null)
  const [video, setVideo] = useState<Playable | null>(null)
  const [state, setState] = useState<'loading' | 'playing' | 'error'>('loading')
  const [error, setError] = useState('')
  const [time, setTime] = useState(0)
  const [duration, setDuration] = useState(0)
  const [cached, setCached] = useState(0)
  const [paused, setPaused] = useState(false)
  const [waiting, setWaiting] = useState(false)
  const [volume, setVolume] = useState(100)
  const [visible, setVisible] = useState(true)
  const [pointed, setPointed] = useState<number | null>(null)
  const [speed, setSpeed] = useState(1)
  // Открытая панель над кнопками.
  const [panel, setPanel] = useState<'tuning' | 'episodes' | null>(null)
  // Куда тянут ползунок. Сама перемотка — одна, когда его отпустили.
  const [dragged, setDragged] = useState<number | null>(null)
  const timeline = useRef<HTMLInputElement>(null)
  const jump = useRef<{ target: number; until: number } | null>(null)
  const lastSeek = useRef(0)
  const laterSeek = useRef<ReturnType<typeof setTimeout>>(undefined)
  const click = useRef<ReturnType<typeof setTimeout>>(undefined)
  const loud = useRef(100)
  const hide = useRef<ReturnType<typeof setTimeout>>(undefined)
  const attempt = useRef(0)
  // Серия играла и оборвалась. Пока связи нет, повторы тоже не откроются.
  const [lost, setLost] = useState(false)
  const current = useRef<Playable | null>(null)
  const [chatting, setChatting] = useState(false)
  // До какой строки чат прочитан.
  const [read, setRead] = useState(lines.at(-1)?.key ?? 0)
  const [note, setNote] = useState<number | null>(null)
  const newest = lines.at(-1)

  const list = info.data?.episodes ?? []
  const saving = useSaving(id, list)
  const { libraryTurn } = useJobs()
  const refresh = info.reload
  // Серия сохранилась: обновляем отметку на кнопке.
  useEffect(() => {
    if (libraryTurn && near === 'guest') refresh()
  }, [libraryTurn, near, refresh])
  const numbers = list.map((episode) => episode.number)
  // Самой серии в списке может не быть: сайт её убрал или открыт список скачанных.
  const next = numbers.find((other) => other > number)
  const previous = numbers.findLast((other) => other < number)

  const wake = useCallback(() => {
    setVisible(true)
    clearTimeout(hide.current)
    hide.current = setTimeout(() => setVisible(false), 3000)
  }, [])

  const open = useCallback(
    async (failed: string | null) => {
      current.current = null
      jump.current = null
      clearTimeout(laterSeek.current)
      setDragged(null)
      setState('loading')
      // События о паузе и ожидании приходят, пока ищется видео, и до экрана не доходят.
      setPaused(false)
      setWaiting(false)
      setVideo(null)
      setTime(0)
      setDuration(0)
      setCached(0)
      setTracks({ audio: [], subtitles: [] })
      try {
        const found = await api.play(id, number, voice, quality, failed)
        if (!found) return
        current.current = found
        setVideo(found)
        setTime(found.position)
      } catch (reason) {
        setError(message(reason))
        setState('error')
      }
    },
    [id, number, voice, quality],
  )

  const go = useCallback((target: number) => navigate(watchLink(id, target, voice), { replace: true }), [navigate, id, voice])

  useEffect(() => {
    attempt.current = 0
    setLost(false)
    void open(null)
  }, [open])

  useEffect(() => {
    document.documentElement.dataset.watching = 'true'
    wake()
    // mpv помнит скорость прошлого просмотра, а список на экране начинается с обычной.
    void api.speed(1)
    api.settings().then(
      (settings) => {
        setSettings(settings)
        setVolume(settings.volume)
        if (settings.volume > 0) loud.current = settings.volume
      },
      () => {},
    )
    return () => {
      delete document.documentElement.dataset.watching
      clearTimeout(hide.current)
      clearTimeout(laterSeek.current)
      clearTimeout(click.current)
      void api.stop()
      void toggleFullscreen(false)
    }
  }, [wake])

  useEffect(() => {
    setVoices([])
    // Рядом озвучка одна: та, что скачал хозяин.
    if (near) return
    let actual = true
    api.voices(id, number).then((list) => actual && setVoices(list), () => {})
    return () => {
      actual = false
    }
  }, [id, number, near])

  useEffect(() => {
    if (!newest) return
    if (chatting) return setRead(newest.key)
    if (newest.key <= read) return
    setNote(newest.key)
    const timer = setTimeout(() => setNote(null), 5000)
    return () => clearTimeout(timer)
    // Прочитанное меняется только вместе с чатом.
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, [newest, chatting])

  const autoplay = settings?.autoplay ?? true
  // Подписка одна на весь просмотр: при переподписке терялись бы события, которые приходят один раз.
  const onEvent = useRef<(event: PlayerEvent) => void>(() => {})
  useEffect(() => {
    onEvent.current = (event) => {
      // События прошлого видео приходят, пока ищется новое.
      const playing = current.current
      if (!playing) return
      switch (event.kind) {
        case 'time':
          // До конца перемотки mpv присылает старое время: ползунок прыгал бы назад.
          if (jump.current && Date.now() < jump.current.until && Math.abs(event.value - jump.current.target) > 1.5) return
          jump.current = null
          // Полминуты играет — значит, прошлый сбой позади.
          if (event.value > playing.position + 30) {
            attempt.current = 0
            setLost(false)
          }
          return setTime(event.value)
        case 'duration':
          return setDuration(event.value)
        case 'cached':
          return setCached(event.value)
        case 'pause':
          return setPaused(event.value)
        case 'buffering':
          return setWaiting(event.value)
        case 'tracks':
          return setTracks(event)
        case 'started':
          return setState('playing')
        case 'ended':
          if (autoplay && next !== undefined) go(next)
          return
        case 'lost':
        case 'error': {
          const offline = lost || event.kind === 'lost'
          setLost(offline)
          attempt.current += 1
          // В обрыве связи плеер сайта не виноват.
          if (!playing.local && attempt.current < ATTEMPTS) return void open(offline ? null : playing.host)
          current.current = null
          setError(event.kind === 'error' ? event.message : '')
          setState('error')
        }
      }
    }
  }, [open, go, next, autoplay, lost])
  useEffect(() => onPlayer((event) => onEvent.current(event)), [])

  const seek = useCallback(
    (seconds: number) => {
      // Пока длина неизвестна, перемотка увела бы в начало и стёрла место остановки.
      if (!duration) return
      const target = Math.min(Math.max(0, seconds), Math.max(0, duration - 1))
      setTime(target)
      jump.current = { target, until: Date.now() + 4000 }
      // Удержанная стрелка просит перемотку десятки раз в секунду, и звук заикается. Отправляем не чаще пяти.
      clearTimeout(laterSeek.current)
      const send = () => {
        lastSeek.current = Date.now()
        void api.seek(target)
      }
      const wait = lastSeek.current + 200 - Date.now()
      if (wait <= 0) send()
      else laterSeek.current = setTimeout(send, wait)
      wake()
    },
    [duration, wake],
  )
  // onChange в React — это каждое движение. Настоящее change приходит один раз, когда ползунок отпустили.
  useEffect(() => {
    const slider = timeline.current
    const onDrop = () => {
      seek(Number(slider?.value))
      setDragged(null)
    }
    slider?.addEventListener('change', onDrop)
    return () => slider?.removeEventListener('change', onDrop)
  }, [seek])
  const changeVolume = useCallback(
    (value: number) => {
      const target = Math.min(100, Math.max(0, value))
      if (target > 0) loud.current = target
      setVolume(target)
      void api.volume(target)
      wake()
    },
    [wake],
  )
  const toggleSound = useCallback(() => changeVolume(volume ? 0 : loud.current), [changeVolume, volume])
  // Громкость запоминаем, когда её перестали крутить.
  useEffect(() => {
    if (!settings || settings.volume === volume) return
    const timer = setTimeout(() => {
      api.settings().then((fresh) => api.saveSettings({ ...fresh, volume })).then(setSettings, () => {})
    }, 600)
    return () => clearTimeout(timer)
  }, [volume, settings])

  // Вышли раньше, чем громкость успела сохраниться.
  const unsaved = useRef<number | null>(null)
  unsaved.current = settings && settings.volume !== volume ? volume : null
  useEffect(
    () => () => {
      const last = unsaved.current
      if (last !== null) api.settings().then((fresh) => api.saveSettings({ ...fresh, volume: last })).catch(() => {})
    },
    [],
  )

  const togglePause = useCallback(() => {
    // Серия кончилась, следующей нет: смотрим её с начала.
    if (paused && duration > 0 && time >= duration - 1) seek(0)
    void api.pause(!paused)
  }, [paused, duration, time, seek])

  const leave = useCallback(() => navigate(-1), [navigate])

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.altKey || event.metaKey) return
      if (event.target instanceof HTMLInputElement && event.target.type === 'text') {
        // Пишут в чат: буквы и пробел — это текст.
        if (event.code === 'Escape') event.target.blur()
        return
      }
      const actions: Record<string, () => unknown> = {
        Space: togglePause,
        KeyK: togglePause,
        ArrowLeft: () => seek(time - 5),
        ArrowRight: () => seek(time + 5),
        KeyJ: () => seek(time - 85),
        KeyL: () => seek(time + 85),
        ArrowUp: () => changeVolume(volume + 5),
        ArrowDown: () => changeVolume(volume - 5),
        KeyM: toggleSound,
        KeyF: () => toggleFullscreen(),
        KeyN: () => next !== undefined && go(next),
        Escape: async () => {
          if (panel) return setPanel(null)
          if (chatting) return setChatting(false)
          const { getCurrentWindow } = await import('@tauri-apps/api/window')
          if ('__TAURI_INTERNALS__' in globalThis && (await getCurrentWindow().isFullscreen())) await toggleFullscreen(false)
          else leave()
        },
      }
      const action = actions[event.code]
      if (!action) return
      event.preventDefault()
      wake()
      void action()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [togglePause, time, volume, next, panel, chatting, seek, changeVolume, toggleSound, go, leave, wake])

  // Без открытого видео mpv не послушается, а экран покажет, будто всё вышло.
  const ready = () => {
    if (state !== 'playing') throw new Error('Серия ещё не играет')
  }
  const track = (list: Track[], id: number) => {
    ready()
    if (!list.some((track) => track.id === id)) throw new Error('Такой дорожки нет')
  }
  useAgent({
    player: () => ({
      state,
      error: state === 'error' ? error || 'связь прервалась' : null,
      id,
      title: info.data?.title ?? null,
      number,
      next: next ?? null,
      previous: previous ?? null,
      voice: video?.voice ?? voice,
      local: video?.local ?? null,
      quality: video?.quality ?? null,
      qualities: video?.qualities ?? [],
      time,
      duration,
      paused,
      buffering: waiting,
      volume,
      speed: room?.playback.speed ?? speed,
      opening: video?.opening ?? null,
      ending: video?.ending ?? null,
      audio: tracks.audio,
      subtitles: tracks.subtitles,
    }),
    again: () => {
      if (state === 'error') {
        attempt.current = 0
        return void open(null)
      }
      return state === 'playing' && paused ? api.pause(false) : undefined
    },
    pause: (value: boolean) => {
      ready()
      return api.pause(value)
    },
    seek: ({ to, by }: { to?: number; by?: number }) => {
      ready()
      seek(to ?? time + by!)
    },
    volume: changeVolume,
    speed: (value: number) => {
      ready()
      setSpeed(value)
      return api.speed(value)
    },
    quality: (value: number) => {
      ready()
      if (!video?.qualities.includes(value)) throw new Error(`Есть только: ${video?.qualities.join(', ')}`)
      setQuality(value)
    },
    audio: (id: number) => {
      track(tracks.audio, id)
      return api.audioTrack(id)
    },
    subtitles: (id: number | null) => {
      if (id === null) ready()
      else track(tracks.subtitles, id)
      return api.subtitleTrack(id)
    },
    fullscreen: (value: boolean) => toggleFullscreen(value),
    stop: leave,
    refresh: () => {
      refresh()
      return api.settings().then((fresh) => {
        // Иначе громкость с экрана тут же записалась бы поверх новой.
        if (settings && fresh.volume !== settings.volume) changeVolume(fresh.volume)
        setSettings(fresh)
      })
    },
  })

  const shown = visible || paused || panel !== null || dragged !== null || state !== 'playing'
  const inside = (segment: Playable['opening']) => segment && time >= segment.start && time < segment.end - 2
  const skip = state === 'playing' && (inside(video?.opening ?? null) ? video!.opening! : null)
  const credits = state === 'playing' && next !== undefined && inside(video?.ending ?? null)

  return (
    <div className={`watch ${shown ? '' : 'watch-idle'}`} data-chat={chatting && !!room} onMouseMove={wake}>
      <div
        className="watch-surface"
        onClick={(event) => {
          // Второй щелчок двойного: паузу не трогаем, иначе звук спотыкается перед полным экраном.
          clearTimeout(click.current)
          if (event.detail > 1) return
          if (panel) return setPanel(null)
          click.current = setTimeout(togglePause, 230)
        }}
        onDoubleClick={() => toggleFullscreen()}
      />

      <header className="watch-top" data-shown={shown} inert={!shown}>
        <IconButton icon="back" label="Назад" onClick={leave} />
        <div>
          <h1>{info.data?.title}</h1>
          <span className="muted">
            Серия {number}
            {video && [video.voice, video.quality ? `${video.quality}p` : '', video.local ? 'с диска' : near ? 'от хозяина лобби' : ''].filter(Boolean).map((part) => `, ${part}`)}
          </span>
        </div>
      </header>

      {(state === 'loading' || waiting) && <Spinner />}
      {state === 'error' && (
        <div className="veil watch-error">
          <h2>{lost ? 'Связь прервалась' : 'Видео не открылось'}</h2>
          <p className="first-up">{lost ? `Место в серии сохранено. ${near ? 'Проверьте, что вы в одной сети с хозяином,' : 'Проверьте интернет'} и попробуйте ещё раз.` : error}</p>
          {!lost && voices.length > 0 && (
            <div className="chips">
              {voices.map(({ name }) => (
                <button key={name} type="button" className="chip" aria-pressed={name === voice} onClick={() => navigate(watchLink(id, number, name), { replace: true })}>
                  {name}
                </button>
              ))}
            </div>
          )}
          <div className="row">
            <Button
              icon="retry"
              main
              onClick={() => {
                attempt.current = 0
                void open(null)
              }}
            >
              Попробовать ещё раз
            </Button>
            <Button onClick={leave}>Назад</Button>
          </div>
        </div>
      )}

      {room && state === 'playing' && (!room.online || room.playback.waiting) && (
        <div className="veil watch-pill" role="status">
          {room.online ? 'Ждём остальных' : 'Связь с лобби пропала, подключаемся…'}
        </div>
      )}
      {room && chatting && (
        <div className="veil watch-chat">
          <Chat close={() => setChatting(false)} />
        </div>
      )}
      {room && !chatting && newest && newest.key === note && (
        <button key={note} type="button" className="veil watch-note" onClick={() => setChatting(true)}>
          {newest.name && <b>{newest.name}</b>} {newest.text}
        </button>
      )}

      {(skip || credits) && (
        <button className="watch-skip" data-low={!shown} onClick={() => (skip ? seek(skip.end) : go(next!))}>
          {skip ? 'Пропустить опенинг' : 'Следующая серия'} <Icon name="next" size={18} />
        </button>
      )}

      <footer className="watch-bottom" data-shown={shown && state !== 'error'} inert={!shown || state === 'error'}>
        <div className="timeline-box">
          <input
            ref={timeline}
            className="timeline"
            type="range"
            min={0}
            max={duration || 1}
            step={1}
            value={duration ? (dragged ?? time) : 0}
            disabled={!duration}
            aria-label="Время"
            aria-valuetext={clock(dragged ?? time)}
            style={{
              '--played': `${duration ? ((dragged ?? time) / duration) * 100 : 0}%`,
              '--cached': `${duration ? (Math.max(cached, time) / duration) * 100 : 0}%`,
            } as React.CSSProperties}
            onChange={(e) => {
              setDragged(Number(e.target.value))
              wake()
            }}
            // Вернули ползунок на прежнее место — события change не будет.
            onPointerUp={() => setTimeout(() => setDragged(null))}
            onPointerCancel={() => setDragged(null)}
            onKeyDown={(e) => e.preventDefault()}
            onMouseMove={(e) => {
              // Ползунок шириной 17 px не доходит центром до краёв полосы.
              const { left, width } = e.currentTarget.getBoundingClientRect()
              setPointed(Math.min(1, Math.max(0, (e.clientX - left - 8.5) / (width - 17))))
            }}
            onMouseLeave={() => setPointed(null)}
          />
          {pointed !== null && duration > 0 && (
            <output style={{ left: `clamp(34px, calc(8.5px + ${pointed} * (100% - 17px)), calc(100% - 34px))` }}>{clock(pointed * duration)}</output>
          )}
        </div>
        <div className="controls">
          <div className="row">
            <IconButton icon={volume ? 'volume' : 'mute'} label={volume ? 'Выключить звук' : 'Включить звук'} title={volume ? 'Выключить звук (M)' : 'Включить звук (M)'} onClick={toggleSound} />
            <input
              className="volume"
              type="range"
              min={0}
              max={100}
              value={volume}
              aria-label="Громкость"
              style={{ '--played': `${volume}%`, '--cached': `${volume}%` } as React.CSSProperties}
              onChange={(e) => changeVolume(Number(e.target.value))}
            />
            <span className="time">
              {clock(dragged ?? time)} / {clock(duration)}
            </span>
          </div>
          <div className="row">
            <IconButton icon="previous" label="Предыдущая серия" disabled={previous === undefined} onClick={() => go(previous!)} />
            <IconButton className="play" icon={paused ? 'play' : 'pause'} label={paused ? 'Смотреть' : 'Пауза'} title={paused ? 'Смотреть (пробел)' : 'Пауза (пробел)'} onClick={togglePause} />
            <IconButton icon="next" label="Следующая серия" title="Следующая серия (N)" disabled={next === undefined} onClick={() => go(next!)} />
          </div>
          <div className="row">
            {voices.length > 0 && (
              <Select
                label="Озвучка"
                icon="voice"
                placeholder={video?.voice ?? voice ?? 'Озвучка'}
                value={voices.find(({ name }) => name === (video?.voice ?? voice))?.name ?? ''}
                onChange={(name) => navigate(watchLink(id, number, name), { replace: true })}
                options={voices.map(({ name }) => ({ value: name, name }))}
              />
            )}
            {room && room.host === room.me && room.members.length > 1 && (
              <IconButton icon="gather" label="Выровнять всех по моему времени" disabled={!room.online || state !== 'playing' || room.playback.waiting} onClick={() => void api.gather()} />
            )}
            {room && (
              <span className="chat-button">
                <IconButton icon="chat" label={`Чат, в лобби ${room.members.length}`} aria-pressed={chatting} onClick={() => setChatting(!chatting)} />
                {!chatting && lines.some((line) => line.from !== null && line.key > read) && <i />}
              </span>
            )}
            {saving.can && info.data && (
              <IconButton
                icon={saving.state(number) === 'saved' ? 'check' : 'download'}
                label={{ saved: 'Серия сохранена', coming: 'Серия сохраняется', none: 'Сохранить себе' }[saving.state(number)]}
                disabled={saving.state(number) !== 'none'}
                onClick={() => saving.save([number])}
              />
            )}
            {(list.length > 1 || room) && (
              <IconButton icon="episodes" label="Серии" aria-expanded={panel === 'episodes'} onClick={() => {
                setPanel(panel === 'episodes' ? null : 'episodes')
                // Пока смотрели, отметки могли измениться.
                info.reload()
              }} />
            )}
            <IconButton icon="settings" label="Качество, скорость и дорожки" aria-expanded={panel === 'tuning'} onClick={() => setPanel(panel === 'tuning' ? null : 'tuning')} />
            <IconButton icon="fullscreen" label="Во весь экран" title="Во весь экран (F)" onClick={() => toggleFullscreen()} />
          </div>
        </div>
        {panel === 'episodes' && (
          <div className="veil tuning watch-episodes" role="group" aria-label="Серии">
            <div className="row spread">
              <h2>{room ? 'Серия для всех в лобби' : 'Серии'}</h2>
              {room && near !== 'guest' && (
                <Button icon="swap" onClick={() => navigate(chooseLink, { replace: true })}>
                  Сменить аниме
                </Button>
              )}
            </div>
            <div className="episodes">
              {list.map((episode) => (
                <button
                  key={episode.number}
                  type="button"
                  className="episode"
                  data-watched={episode.watched}
                  aria-label={`Серия ${episode.number}`}
                  aria-pressed={episode.number === number}
                  onClick={() => {
                    setPanel(null)
                    if (episode.number !== number) go(episode.number)
                  }}
                >
                  {episode.number}
                </button>
              ))}
            </div>
          </div>
        )}
        {panel === 'tuning' && (
          <div className="veil tuning" role="group" aria-label="Качество, скорость и дорожки">
            {video && video.qualities.length > 1 && (
              <Choice name="Качество" value={video.quality} onChange={setQuality} options={video.qualities.map((value) => ({ value, name: `${value}p` }))} />
            )}
            <Choice
              name="Скорость"
              value={room?.playback.speed ?? speed}
              options={speeds}
              onChange={(value) => {
                setSpeed(value)
                void api.speed(value)
              }}
            />
            {tracks.audio.length > 1 && (
              <Choice
                name="Звук"
                value={tracks.audio.find((track) => track.selected)?.id ?? 0}
                options={tracks.audio.map((track) => ({ value: track.id, name: track.name }))}
                onChange={(id) => {
                  setTracks((old) => ({ ...old, audio: old.audio.map((track) => ({ ...track, selected: track.id === id })) }))
                  void api.audioTrack(id)
                }}
              />
            )}
            {tracks.subtitles.length > 0 && (
              <Choice
                name="Субтитры"
                value={tracks.subtitles.find((track) => track.selected)?.id ?? 0}
                options={[{ value: 0, name: 'Нет' }, ...tracks.subtitles.map((track) => ({ value: track.id, name: track.name }))]}
                onChange={(id) => {
                  setTracks((old) => ({ ...old, subtitles: old.subtitles.map((track) => ({ ...track, selected: track.id === id })) }))
                  void api.subtitleTrack(id || null)
                }}
              />
            )}
          </div>
        )}
      </footer>
    </div>
  )
}
