import { useCallback, useEffect, useRef, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { api, message, onPlayer, toggleFullscreen, type Playable, type Settings, type Track, type Voice } from '../api'
import { clock, useLoad } from '../lib'
import { watchLink } from '../links'
import { Button, Icon, IconButton, Spinner } from '../ui'

const ATTEMPTS = 3

/** Название и номера серий. Без сети берём их из библиотеки. */
async function about(id: string): Promise<{ title: string; numbers: number[] }> {
  try {
    const title = await api.title(id)
    return { title: title.title, numbers: title.episodes.map((episode) => episode.number) }
  } catch (error) {
    const saved = (await api.library()).find((title) => title.id === id)
    if (!saved) throw error
    return { title: saved.title, numbers: saved.episodes.filter((e) => e.available).map((e) => e.number) }
  }
}

export function WatchPage() {
  const params = useParams()
  const [search] = useSearchParams()
  const id = params.id!
  const number = Number(params.number)
  const voice = search.get('voice')
  const navigate = useNavigate()

  const info = useLoad(() => about(id), id)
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
  const loud = useRef(100)
  const hide = useRef<ReturnType<typeof setTimeout>>(undefined)
  const attempt = useRef(0)
  const current = useRef<Playable | null>(null)

  const numbers = info.data?.numbers ?? []
  const next = numbers[numbers.indexOf(number) + 1]

  const wake = useCallback(() => {
    setVisible(true)
    clearTimeout(hide.current)
    hide.current = setTimeout(() => setVisible(false), 3000)
  }, [])

  const open = useCallback(
    async (failed: string | null) => {
      current.current = null
      setState('loading')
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
      void api.stop()
      void toggleFullscreen(false)
    }
  }, [wake])

  useEffect(() => {
    setVoices([])
    let actual = true
    api.voices(id, number).then((list) => actual && setVoices(list), () => {})
    return () => {
      actual = false
    }
  }, [id, number])

  const autoplay = settings?.autoplay ?? true
  useEffect(
    () =>
      onPlayer((event) => {
        // События прошлого видео приходят, пока ищется новое.
        const playing = current.current
        if (!playing) return
        switch (event.kind) {
          case 'time':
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
          case 'error':
            attempt.current += 1
            if (!playing.local && attempt.current < ATTEMPTS) return void open(playing.host)
            current.current = null
            setError(event.message)
            setState('error')
        }
      }),
    [open, go, next, autoplay],
  )

  const seek = useCallback(
    (seconds: number) => {
      const target = Math.min(Math.max(0, seconds), Math.max(0, duration - 1))
      setTime(target)
      void api.seek(target)
      wake()
    },
    [duration, wake],
  )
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

  const leave = useCallback(() => navigate(-1), [navigate])

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.target instanceof HTMLSelectElement || event.ctrlKey || event.altKey || event.metaKey) return
      const actions: Record<string, () => unknown> = {
        Space: () => api.pause(!paused),
        KeyK: () => api.pause(!paused),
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
  }, [paused, time, volume, next, seek, changeVolume, toggleSound, go, leave, wake])

  const shown = visible || paused || state !== 'playing'
  const inside = (segment: Playable['opening']) => segment && time >= segment.start && time < segment.end - 2
  const skip = state === 'playing' && (inside(video?.opening ?? null) ? video!.opening! : null)
  const credits = state === 'playing' && next !== undefined && inside(video?.ending ?? null)

  return (
    <div className={`watch ${shown ? '' : 'watch-idle'}`} onMouseMove={wake}>
      <div className="watch-surface" onClick={() => api.pause(!paused)} onDoubleClick={() => toggleFullscreen()} />

      <header className="watch-top" hidden={!shown}>
        <IconButton icon="back" label="Назад" onClick={leave} />
        <div>
          <h1>{info.data?.title}</h1>
          <span className="muted">
            Серия {number}
            {video && `, ${video.voice}, ${video.quality}p${video.local ? ', с диска' : ''}`}
          </span>
        </div>
      </header>

      {(state === 'loading' || waiting) && <Spinner />}
      {state === 'error' && (
        <div className="veil watch-error">
          <h2>Видео не открылось</h2>
          <p className="first-up">{error}</p>
          {voices.length > 0 && (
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

      {(skip || credits) && (
        <button className="veil watch-skip" onClick={() => (skip ? seek(skip.end) : go(next!))}>
          {skip ? 'Пропустить опенинг' : 'Следующая серия'} <Icon name="next" size={18} />
        </button>
      )}

      <footer className="watch-bottom" hidden={!shown || state === 'error'}>
        <div className="timeline-box">
          <input
            className="timeline"
            type="range"
            min={0}
            max={duration || 1}
            step={1}
            value={time}
            disabled={!duration}
            aria-label="Время"
            aria-valuetext={clock(time)}
            style={{
              '--played': `${(time / (duration || 1)) * 100}%`,
              '--cached': `${(Math.max(cached, time) / (duration || 1)) * 100}%`,
            } as React.CSSProperties}
            onChange={(e) => seek(Number(e.target.value))}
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
        <div className="row">
          <IconButton className="play" icon={paused ? 'play' : 'pause'} label={paused ? 'Смотреть' : 'Пауза'} title={paused ? 'Смотреть (пробел)' : 'Пауза (пробел)'} onClick={() => api.pause(!paused)} />
          <IconButton icon="next" label="Следующая серия" title="Следующая серия (N)" disabled={next === undefined} onClick={() => go(next!)} />
          <span className="time">
            {clock(time)} / {clock(duration)}
          </span>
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
          <span className="grow" />
          {voices.length > 0 && (
            <label className="field">
              <Icon name="voice" size={18} />
              <select
                aria-label="Озвучка"
                value={voices.find(({ name }) => name === (video?.voice ?? voice))?.name ?? ''}
                onChange={(e) => navigate(watchLink(id, number, e.target.value), { replace: true })}
              >
                {!voices.some(({ name }) => name === (video?.voice ?? voice)) && <option value="">{video?.voice ?? voice ?? 'Озвучка'}</option>}
                {voices.map(({ name }) => (
                  <option key={name}>{name}</option>
                ))}
              </select>
            </label>
          )}
          {tracks.audio.length > 1 && (
            <select
              aria-label="Звуковая дорожка"
              title="Звуковая дорожка"
              value={tracks.audio.find((track) => track.selected)?.id ?? ''}
              onChange={(e) => {
                const id = Number(e.target.value)
                setTracks((old) => ({ ...old, audio: old.audio.map((track) => ({ ...track, selected: track.id === id })) }))
                void api.audioTrack(id)
              }}
            >
              {tracks.audio.map((track) => (
                <option key={track.id} value={track.id}>
                  Звук: {track.name}
                </option>
              ))}
            </select>
          )}
          {tracks.subtitles.length > 0 && (
            <select
              aria-label="Субтитры"
              title="Субтитры"
              value={tracks.subtitles.find((track) => track.selected)?.id ?? ''}
              onChange={(e) => {
                const id = e.target.value ? Number(e.target.value) : null
                setTracks((old) => ({ ...old, subtitles: old.subtitles.map((track) => ({ ...track, selected: track.id === id })) }))
                void api.subtitleTrack(id)
              }}
            >
              <option value="">Без субтитров</option>
              {tracks.subtitles.map((track) => (
                <option key={track.id} value={track.id}>
                  Субтитры: {track.name}
                </option>
              ))}
            </select>
          )}
          {video && video.qualities.length > 1 && (
            <select aria-label="Качество" title="Качество" value={video.quality} onChange={(e) => setQuality(Number(e.target.value))}>
              {video.qualities.map((value) => (
                <option key={value} value={value}>
                  {value}p
                </option>
              ))}
            </select>
          )}
          <label className="field">
            <select aria-label="Скорость" defaultValue="1" onChange={(e) => api.speed(Number(e.target.value))}>
              {[0.75, 1, 1.25, 1.5, 2].map((value) => (
                <option key={value} value={value}>
                  {String(value).replace('.', ',')}×
                </option>
              ))}
            </select>
          </label>
          <IconButton icon="fullscreen" label="Во весь экран" title="Во весь экран (F)" onClick={() => toggleFullscreen()} />
        </div>
      </footer>
    </div>
  )
}
