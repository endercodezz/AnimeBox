import type { Event, UnlistenFn } from '@tauri-apps/api/event'

export type Hit = {
  id: string
  key: string
  title: string
  original: string | null
  poster: string | null
  year: number | null
  kind: string | null
}
export type SourceResult = { source: string; label: string; hits: Hit[]; error: string | null }
export type FreshTitle = Hit & { episode: number | null; description: string | null }
export type FreshShelf = { source: string; name: string; items: FreshTitle[] }
export type Episode = {
  number: number
  name: string | null
  position: number
  duration: number
  watched: boolean
  downloaded: boolean
}
export type List = 'watching' | 'planned' | 'completed' | 'paused' | 'dropped'
export type ListedTitle = {
  id: string
  title: string
  poster: string | null
  year: number | null
  list: List
  watched: number
  total: number | null
}
export type Title = {
  id: string
  source: string
  title: string
  original: string | null
  poster: string | null
  year: number | null
  description: string
  genres: string[]
  list: List | null
  episodes: Episode[]
}
export type Voice = { name: string; subtitles: boolean }
export type Segment = { start: number; end: number }
export type Playable = {
  url: string
  local: boolean
  voice: string
  host: string
  quality: number
  qualities: number[]
  position: number
  opening: Segment | null
  ending: Segment | null
}
export type JobState = 'queued' | 'running' | 'paused' | 'done' | 'failed'
export type Job = {
  id: number
  title_id: string
  title: string
  poster: string | null
  number: number
  voice: string | null
  quality: number
  state: JobState
  error: string | null
  progress: number | null
  bytes: number
  speed: number
  compressing: boolean
}
export type SavedEpisode = {
  number: number
  voice: string
  quality: number
  size: number
  position: number
  duration: number
  watched: boolean
  available: boolean
}
export type SavedTitle = {
  id: string
  title: string
  poster_file: string | null
  poster: string | null
  year: number | null
  description: string
  size: number
  episodes: SavedEpisode[]
}
export type HistoryItem = {
  id: string
  title: string
  poster: string | null
  number: number
  voice: string
  position: number
  duration: number
}
export type Settings = {
  library: string
  quality: number
  disabled: string[]
  parallel: number
  compress: boolean
  compress_height: number
  compress_crf: number
  proxy: string | null
  autoplay: boolean
  subtitles_first: boolean
  volume: number
  discord: boolean
  discord_hide: boolean
  room_pass: string
  room_name: string
  auto_update: boolean
  /** Пускать ИИ-агента по MCP. */
  mcp: boolean
  mcp_key: string
  mcp_port: number
}
/** Где человек сейчас. Названия совпадают с `Place` в `discord.rs`. */
export type Place =
  | { kind: 'home' | 'search' | 'lists' | 'together' | 'library' | 'settings' | 'idle' }
  | { kind: 'downloads'; active: number }
  | { kind: 'title'; title: string; poster: string | null }
export type UpdateState =
  | { kind: 'unknown' | 'checking' | 'latest' }
  | { kind: 'failed'; reason: string | null }
  | { kind: 'available' | 'ready'; version: string }
  | { kind: 'loading'; version: string; percent: number }
export type RoomView = {
  server: string
  code: string
  title: string
  me: number
  host: number | null
  members: { id: number; name: string }[]
  playback: {
    turn: number
    media: { id: string; number: number; voice: string; title: string } | null
    position: number
    at: number
    paused: boolean
    waiting: boolean
    speed: number
    by: number | null
  }
  online: boolean
}
export type Lobby = { code: string; title: string; people: string[]; media: RoomView['playback']['media'] }
/** Кто мы в лобби рядом. */
export type Role = 'host' | 'guest'
/** `online` — есть ли Wi-Fi или кабель. */
export type Nearby = { online: boolean; lobbies: { id: string; name: string }[] }
/** Аниме, которое смотрят рядом. */
export type Shared = { title: string; poster: string | null; poster_file: string | null; episodes: Episode[] }
export type Knock = { kind: 'here'; id: number; name: string } | { kind: 'gone'; id: number }
export type RoomEvent =
  | { kind: 'state'; view: RoomView }
  | { kind: 'chat'; from: number; name: string; text: string }
  | { kind: 'closed'; reason: string }
/** Просьба ИИ-агента. На каждую отвечаем `agentAnswer`. */
export type AgentAsk = { id: number; action: string; args: unknown }
/** Файл `.animebox`, который тащат в окно. */
export type PassEvent = { kind: 'over' | 'away' } | { kind: 'file'; text: string } | { kind: 'wrong'; reason: string }
export type Imported = { episodes: number; history: number; missing: number; library: string }
export type SourceInfo = { id: string; label: string; enabled: boolean }
export type Checked = { kind: 'works'; quality: number; host: string } | { kind: 'searchOnly' } | { kind: 'broken'; stage: string; error: string }
export type Rescanned = { added: number; removed: number; unknown: string[] }
export type CoreEvent = { kind: 'job'; job: Job } | { kind: 'jobRemoved'; id: number } | { kind: 'libraryChanged' }
export type Track = { id: number; name: string; selected: boolean }
export type PlayerEvent =
  | { kind: 'time' | 'duration' | 'cached'; value: number }
  | { kind: 'pause' | 'buffering'; value: boolean }
  | { kind: 'tracks'; audio: Track[]; subtitles: Track[] }
  | { kind: 'started' | 'ended' | 'lost' }
  | { kind: 'error'; message: string }

export const inApp = '__TAURI_INTERNALS__' in globalThis

async function call<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  if (!inApp) {
    // В обычном браузере приложение показывает примерные данные: удобно править интерфейс.
    const { fake } = await import('./fake')
    return fake(command, args) as T
  }
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<T>(command, args)
}

export const api = {
  /** `each` получает ответ каждого сайта сразу, не дожидаясь остальных. */
  search: async (query: string, each: (result: SourceResult) => void = () => {}) => {
    if (!inApp) return call<SourceResult[]>('search')
    const { Channel } = await import('@tauri-apps/api/core')
    return call<SourceResult[]>('search', { query, found: new Channel<SourceResult>(each) })
  },
  discover: () => call<FreshShelf[]>('discover'),
  /** Файл крупного постера. `null` — его ещё нет на диске, показываем тот, что на сайте. */
  art: (title: string, original: string | null, year: number | null) => call<string | null>('art', { title, original, year }),
  title: (id: string) => call<Title>('title', { id }),
  voices: (id: string, number: number) => call<Voice[]>('voices', { id, number }),
  play: (id: string, number: number, voice: string | null, quality: number | null, failed: string | null) =>
    call<Playable | null>('play', { id, number, voice, quality, failed }),
  stop: () => call<void>('stop'),
  pause: (value: boolean) => call<void>('pause', { value }),
  seek: (seconds: number) => call<void>('seek', { seconds }),
  speed: (value: number) => call<void>('speed', { value }),
  audioTrack: (track: number) => call<void>('audio_track', { track }),
  subtitleTrack: (track: number | null) => call<void>('subtitle_track', { track }),
  volume: (value: number) => call<void>('volume', { value }),
  download: (id: string, numbers: number[], voice: string | null) => call<number>('download', { id, numbers, voice }),
  jobs: () => call<Job[]>('jobs'),
  pauseJob: (job: number) => call<void>('pause_job', { job }),
  resumeJob: (job: number) => call<void>('resume_job', { job }),
  removeJob: (job: number) => call<void>('remove_job', { job }),
  library: () => call<SavedTitle[]>('library'),
  rescan: () => call<Rescanned>('rescan'),
  deleteEpisode: (id: string, number: number) => call<void>('delete_episode', { id, number }),
  history: () => call<HistoryItem[]>('history'),
  forget: (id: string) => call<void>('forget', { id }),
  lists: () => call<ListedTitle[]>('lists'),
  setList: (id: string, list: List | null) => call<void>('set_list', { id, list }),
  markWatched: (id: string, numbers: number[], watched: boolean) => call<void>('mark_watched', { id, numbers, watched }),
  settings: () => call<Settings>('settings'),
  saveSettings: (settings: Settings) => call<Settings>('save_settings', { settings }),
  /** Адрес для ИИ-агента. `error` — почему не включилось. */
  agentStatus: () => call<{ address: string; error: string | null }>('agent_status'),
  agentAnswer: (id: number, value: unknown, error: string | null) => call<void>('agent_answer', { id, value, error }),
  sources: () => call<SourceInfo[]>('sources'),
  checkSource: (id: string) => call<Checked>('check_source', { id }),
  diagnostics: () => call<string>('diagnostics'),
  discordAvailable: () => call<boolean>('discord_available'),
  showPlace: (place: Place) => call<void>('show_place', { place }),
  room: () => call<RoomView | null>('room'),
  pickPass: () => call<string | null>('pick_pass'),
  openPass: (file: string, password: string) => call<void>('open_pass', { file, password }),
  lobbies: () => call<{ address: string; lobbies: Lobby[] }>('lobbies'),
  joinRoom: (name: string, code: string | null, title: string) => call<RoomView>('join_room', { name, code, title }),
  gather: () => call<boolean>('gather'),
  /** `sweep` — искать старательнее, но дольше шуметь в сети. */
  nearby: (sweep: boolean) => call<Nearby>('nearby', { sweep }),
  nearbyRole: () => call<Role | null>('nearby_role'),
  hostNearby: (name: string) => call<RoomView>('host_nearby', { name }),
  /** Ждёт решения хозяина. `null` — передумали. */
  enterNearby: (id: string, name: string) => call<RoomView | null>('enter_nearby', { id, name }),
  cancelNearby: () => call<void>('cancel_nearby'),
  answerKnock: (id: number, allow: boolean) => call<void>('answer_knock', { id, allow }),
  /** «Сохранить себе»: сколько серий хозяина добавлено в загрузки. */
  saveNearby: (id: string, numbers: number[]) => call<number>('save_nearby', { id, numbers }),
  shared: (id: string) => call<Shared>('shared', { id }),
  leaveRoom: () => call<void>('leave_room'),
  skipMedia: () => call<void>('skip_media'),
  say: (text: string) => call<void>('say', { text }),
  pickFolder: () => call<string | null>('pick_folder'),
  program: () => call<{ version: string; update: UpdateState | null }>('update_state'),
  /** Без `download` только узнаёт, вышла ли новая версия. */
  checkUpdate: (download: boolean) => call<void>('check_update', { download }),
  restartToUpdate: () => call<void>('restart_to_update'),
  /** Программу обновили, а «Что нового» ещё не закрывали. `from: null` — прошлая версия неизвестна. */
  updated: () => call<{ from: string | null } | null>('updated'),
  newsSeen: () => call<void>('news_seen'),
  /** Адреса знает сама программа: другой сайт отсюда не открыть. */
  openPage: (page: 'repository' | 'author' | 'issues') => call<void>('open_page', { page }),
  importOld: (folder: string) => call<Imported>('import_old', { folder }),
}

function listen<T>(name: string, handler: (payload: T) => void): () => void {
  if (!inApp) return () => {}
  let stop: UnlistenFn | null = null
  let closed = false
  void import('@tauri-apps/api/event').then(async ({ listen }) => {
    const unlisten = await listen<T>(name, (event: Event<T>) => handler(event.payload))
    if (closed) unlisten()
    else stop = unlisten
  })
  return () => {
    closed = true
    stop?.()
  }
}

export const onCore = (handler: (event: CoreEvent) => void) => listen('core', handler)
export const onRoom = (handler: (event: RoomEvent) => void) => listen('room', handler)
export function onKnock(handler: (event: Knock) => void): () => void {
  if (inApp) return listen('knock', handler)
  const show = (event: globalThis.Event) => handler((event as CustomEvent<Knock>).detail)
  window.addEventListener('fake-knock', show)
  return () => window.removeEventListener('fake-knock', show)
}
export const onPass = (handler: (event: PassEvent) => void) => listen('pass', handler)
export const onAgent = (handler: (ask: AgentAsk) => void) => listen('agent', handler)
export const onUpdate = (handler: (state: UpdateState) => void) => listen('update', handler)
export function onPlayer(handler: (event: PlayerEvent) => void): () => void {
  if (inApp) return listen('player', handler)
  // В обычном браузере видео нет: показываем плеер так, будто серия уже играет.
  const timer = setTimeout(() => {
    handler({ kind: 'duration', value: 1420 })
    handler({ kind: 'cached', value: 300 })
    handler({ kind: 'time', value: 75 })
    handler({
      kind: 'tracks',
      audio: [{ id: 1, name: 'русский', selected: true }, { id: 2, name: 'японский', selected: false }],
      subtitles: [{ id: 1, name: 'русский', selected: false }],
    })
    handler({ kind: 'started' })
  }, 600)
  return () => clearTimeout(timer)
}

export async function toggleFullscreen(value?: boolean): Promise<boolean> {
  if (!inApp) return false
  const { getCurrentWindow } = await import('@tauri-apps/api/window')
  const window = getCurrentWindow()
  const next = value ?? !(await window.isFullscreen())
  await window.setFullscreen(next)
  return next
}

/** То же, что convertFileSrc из @tauri-apps/api, но без загрузки модуля. */
export function fileUrl(file: string): string {
  if (!inApp) return file
  const path = encodeURIComponent(file)
  return navigator.userAgent.includes('Windows') ? `http://asset.localhost/${path}` : `asset://localhost/${path}`
}

/** Постер скачанного тайтла берём с диска: так библиотека не меняется без интернета. */
export const savedPoster = (title: Pick<SavedTitle, 'poster' | 'poster_file'>): string | null => (title.poster_file && inApp ? fileUrl(title.poster_file) : title.poster)

export const message = (error: unknown) => (error instanceof Error ? error.message : String(error))
