/** Примерные данные для разработки интерфейса в обычном браузере. */
import type { Job, List, ListedTitle, SavedTitle, Settings, Title } from './api'

// Настоящие постеры: на заглушках не видно, как стекло работает с артом.
const posters = [
  '65/6596e15932cb7299119320',
  '65/6515ec6ebe476944952501',
  '67/6763fcaa99185235944610',
  '5a/5a401b086331f',
  '5b/5bb0bad2ac363971074555',
  '5a/5a6e62aa912c4',
].map((path) => `https://img.animego.me/anime/${path}`)

const large = [
  '5680/dbea6bd3879512c3847373021f6e2940',
  '52991/dc841cc9fce2aa1e9907a4b61c5d1d92',
  '9253/475db7c6df0f11d567138322aebf411b',
  '32281/279580fb7589fe16df042f043f4bc6f3',
  '33352/ca7dab80729f41d67712d5a1f0f95a43',
  '1/6ad45d9decad83014a484a54f4dba6a7',
].map((path) => `https://shikimori.io/uploads/poster/animes/${path}.jpeg`)

const names = ['Кэйон!', 'Провожающая в последний путь Фрирен', 'Врата Штейна', 'Твоё имя', 'Вайолет Эвергарден', 'Ковбой Бибоп']
const hits = names.map((title, i) => ({
  id: `animego:/anime/${i}`,
  key: `/anime/${i}`,
  title,
  original: i === 0 ? 'K-On!' : null,
  poster: posters[i],
  year: 2009 + i * 2,
  kind: i === 3 ? 'Фильм' : 'Сериал',
}))

const kinds: List[] = ['watching', 'planned', 'completed', 'watching', 'paused', 'dropped']
let lists: ListedTitle[] = hits.map((hit, i) => ({ ...hit, list: kinds[i], watched: [8, 0, 24, 1, 5, 2][i], total: [12, 28, 24, 1, 13, 26][i] }))
const marks = new Set([0, 1, 2])

const title = (id: string): Title => {
  const index = Number(id.split('/').pop()) || 0
  return {
    ...hits[index % hits.length],
    id,
    source: 'AnimeGO',
    description:
      'Судьба непопулярных школьных клубов всегда одинакова. Сначала не находится необходимое количество новичков для замены выпускников, затем клуб закрывают. Непутёвая и весёлая Рицу решает, что клуб лёгкой музыки этого не заслужил.',
    genres: ['Комедия', 'Музыка', 'Школа'],
    list: lists.find((item) => item.id === id)?.list ?? null,
    episodes: Array.from({ length: 28 }, (_, i) => ({
      number: i === 12 ? 12.5 : i > 12 ? i : i + 1,
      name: i % 3 === 0 ? 'Отъезд' : null,
      position: i < 3 ? 1420 : i === 3 ? 640 : 0,
      duration: i < 4 ? 1420 : 0,
      watched: marks.has(i),
      downloaded: i > 1 && i < 7,
    })),
  }
}

let jobs: Job[] = (['running', 'queued', 'paused', 'failed', 'done', 'running'] as const).map((state, i) => ({
  id: i + 1,
  title_id: hits[i % 2].id,
  title: hits[i % 2].title,
  poster: hits[i % 2].poster,
  number: i + 4,
  voice: 'AniLibria',
  quality: 1080,
  state,
  error: state === 'failed' ? 'ни один плеер не отдал видео: kodik — сайт не отвечает' : null,
  progress: state === 'running' ? 0.42 : null,
  bytes: 180_000_000,
  speed: state === 'running' ? 5_300_000 : 0,
  compressing: i === 5,
}))

const library: SavedTitle[] = [2, 3, 1].map((n) => hits[n]).map((hit, i) => ({
  ...hit,
  poster_file: null,
  description: title(hit.id).description,
  size: 2_100_000_000 * (i + 1),
  episodes: Array.from({ length: 5 + i }, (_, n) => ({
    number: n + 1,
    voice: 'AniLibria',
    quality: 1080,
    size: 420_000_000,
    position: n === 0 ? 1400 : 0,
    duration: 1420,
    watched: n === 0,
    available: n !== 4,
  })),
}))

let settings: Settings = {
  library: 'D:\\Видео\\AnimeBox',
  quality: 1080,
  disabled: ['anilib'],
  parallel: 2,
  compress: true,
  compress_height: 720,
  compress_crf: 23,
  proxy: null,
  autoplay: true,
  subtitles_first: false,
  volume: 80,
  discord: true,
  discord_hide: false,
  room_pass: 'animebox:anime.example.org/пример',
  room_name: 'Аня',
  auto_update: true,
  mcp: false,
  mcp_key: 'ПРИМЕРКЛЮЧА',
  mcp_port: 7737,
}

export function fake(command: string, args: Record<string, unknown>): unknown {
  switch (command) {
    case 'search':
      return [
        { source: 'animego', label: 'AnimeGO', hits, error: null },
        { source: 'yummy', label: 'Yummy Anime', hits: hits.slice(0, 2).map((h) => ({ ...h, id: h.id.replace('animego', 'yummy') })), error: null },
        { source: 'animevost', label: 'AnimeVost', hits: [], error: 'сайт не отвечает' },
      ]
    case 'update_state':
      return { version: '3.1.0', update: { kind: 'ready', version: '3.1.1' } }
    case 'updated':
      // Окно закрывает собой всё, поэтому в примере его зовут отдельно: `localStorage.news = 1`.
      return localStorage.getItem('news') ? { from: null } : null
    case 'news_seen':
      return localStorage.removeItem('news')
    case 'discover':
      return ['Новые серии', 'Лучшее из того, что выходит'].map((name, i) => ({
        name,
        source: 'AniLiberty',
        items: (i ? hits.toReversed() : hits).map((hit, n) => ({ ...hit, episode: i ? null : n + 3, description: title(hit.id).description })),
      }))
    case 'art':
      return large[names.indexOf(String(args.title))] ?? null
    case 'title':
      return title(String(args.id))
    case 'voices':
      return ['AniLibria', 'Dream Cast', 'AniDUB', 'SHIZA Project', 'Субтитры'].map((name) => ({ name, subtitles: name === 'Субтитры' })).sort((a, b) => (settings.subtitles_first ? Number(b.subtitles) - Number(a.subtitles) : 0))
    case 'play':
      return { url: '', local: false, voice: args.voice ?? 'AniLibria', host: 'kodik', quality: args.quality ?? 720, qualities: [1080, 720, 480], position: 0, opening: { start: 0, end: 90 }, ending: null }
    case 'save_nearby':
    case 'download':
      return (args.numbers as number[]).length
    case 'jobs':
      return jobs
    case 'remove_job':
      jobs = jobs.filter((job) => job.id !== args.job)
      return undefined
    case 'library':
      return library
    case 'rescan':
      return { added: 2, removed: 1, unknown: ['Старые записи'] }
    case 'history':
      return [1, 0, 4, 5].map((n) => hits[n]).map((hit, i) => ({ ...hit, number: i + 3, voice: 'AniLibria', position: 300 + i * 260, duration: 1420 }))
    case 'lists':
      return lists
    case 'set_list': {
      const known = hits.find((hit) => hit.id === args.id)
      lists = lists.filter((item) => item.id !== args.id)
      if (args.list && known) lists = [{ ...known, list: args.list as List, watched: marks.size, total: 28 }, ...lists]
      return undefined
    }
    case 'mark_watched':
      for (const episode of title('').episodes.entries())
        if ((args.numbers as number[]).includes(episode[1].number)) args.watched ? marks.add(episode[0]) : marks.delete(episode[0])
      return undefined
    case 'settings':
      return settings
    case 'save_settings':
      settings = args.settings as Settings
      return settings
    case 'agent_status':
      return { address: 'http://127.0.0.1:7737/mcp', error: null }
    case 'sources':
      return ['AniLiberty', 'AnimeGO', 'Yummy Anime', 'AnimeVost', 'AniLib', 'Dream Cast', 'SameBand'].map((label) => {
        const id = label.toLowerCase().split(' ')[0]
        return { id, label, enabled: !settings.disabled.includes(id) }
      })
    case 'check_source':
      if (args.id === 'anilib') return { kind: 'broken', stage: 'поиск', error: 'сайт ответил 403' }
      return args.id === 'sameband' ? { kind: 'searchOnly' } : { kind: 'works', quality: 1080, host: 'kodik' }
    case 'diagnostics':
      return 'mpv 0.40.0\nAnimeBox 3.0.0\nСистема: windows (x86_64)\nffmpeg: ffmpeg version 8.0\nДанные: ~\\AppData\\Roaming\\AnimeBox\n\nЖурнал:\nWARN AnimeVost: сайт не отвечает'
    case 'discord_available':
      return true
    case 'gather':
      return true
    case 'pick_pass':
      return 'AXk3пример'
    case 'open_pass':
      settings = { ...settings, room_pass: 'animebox:anime.example.org/пример' }
      return undefined
    case 'lobbies':
      return {
        address: 'anime.example.org',
        lobbies: [
          { code: 'KVNE72HM', title: 'Ночной сеанс', people: ['Миша', 'Лёва'], media: { id: hits[0].id, number: 5, voice: 'AniLibria', title: hits[0].title } },
          { code: 'WXYZ2345', title: 'Лобби', people: ['Катя'], media: null },
        ],
      }
    case 'nearby':
      return { online: true, lobbies: [{ id: 'dima', name: 'Дима' }] }
    case 'nearby_role':
      return null
    case 'host_nearby':
      setTimeout(() => window.dispatchEvent(new CustomEvent('fake-knock', { detail: { kind: 'here', id: 1, name: 'Дима' } })), 1500)
      return { ...(fake('join_room', { name: args.name, title: args.name, code: null }) as object), members: [{ id: 1, name: args.name }] }
    case 'enter_nearby':
      return new Promise((enter) => setTimeout(enter, 2500, { ...(fake('join_room', { name: args.name, title: 'Дима', code: 'A' }) as object), host: 2, members: [{ id: 1, name: args.name }, { id: 2, name: 'Дима' }] }))
    case 'shared': {
      const { title: name, poster, episodes } = title(String(args.id))
      return { title: name, poster, poster_file: null, episodes: episodes.slice(0, 6) }
    }
    case 'join_room':
      return {
        server: 'anime.example.org',
        code: 'KVNE72HM',
        title: args.title || 'Ночной сеанс',
        me: 1,
        host: 1,
        members: [{ id: 1, name: args.name || 'Гость' }, { id: 2, name: 'Миша' }],
        playback: { turn: 0, media: args.code ? { id: hits[0].id, number: 5, voice: 'AniLibria', title: hits[0].title } : null, position: 0, at: 0, paused: true, waiting: false, speed: 1, by: null },
        online: true,
      }
    case 'pick_folder':
      return 'D:\\AnimeBox-2.0'
    case 'import_old':
      return { episodes: 24, history: 61, missing: 2, library: 'D:\\AnimeBox-2.0\\library' }
    default:
      return null
  }
}
