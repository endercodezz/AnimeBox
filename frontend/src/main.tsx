import '@fontsource-variable/onest/wght.css'
import '@fontsource-variable/geologica/wght.css'
import { StrictMode, useEffect } from 'react'
import { createRoot } from 'react-dom/client'
import { HashRouter, NavLink, Outlet, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import './style.css'
import { JobsProvider, useJobs } from './jobs'
import { startPresses, useDrop, useLens } from './liquid'
import { PassDrop } from './pass'
import { DownloadsPage } from './pages/Downloads'
import { HomePage } from './pages/Home'
import { LibraryPage, SavedTitlePage } from './pages/Library'
import { ListsPage } from './pages/Lists'
import { SearchPage } from './pages/Search'
import { SettingsPage } from './pages/Settings'
import { TitlePage } from './pages/Title'
import { TogetherPage } from './pages/Together'
import { WatchPage } from './pages/Watch'
import { Presence } from './presence'
import { RoomProvider } from './room'
import { Stage } from './stage'
import { Icon, IconButton, ToastProvider, useToast, type IconName } from './ui'
import { useUpdate } from './update'

const sections: { to: string; name: string; icon: IconName }[] = [
  { to: '/', name: 'Главная', icon: 'home' },
  { to: '/search', name: 'Поиск', icon: 'search' },
  { to: '/lists', name: 'Списки', icon: 'lists' },
  { to: '/together', name: 'Вместе', icon: 'people' },
  { to: '/library', name: 'На диске', icon: 'library' },
  { to: '/downloads', name: 'Загрузки', icon: 'download' },
  { to: '/settings', name: 'Настройки', icon: 'settings' },
]

function Dock() {
  const { pathname } = useLocation()
  const { jobs } = useJobs()
  const active = jobs.filter((job) => job.state === 'running' || job.state === 'queued').length
  const { box, drop } = useDrop<HTMLElement>(`${pathname} ${active}`)
  useLens(box)
  return (
    <div className="dock-place">
      <nav ref={box} className="dock glass" aria-label="Разделы">
        <i ref={drop} className="drop" />
        {sections.map(({ to, name, icon }) => (
          <NavLink key={to} to={to} end={to === '/'} className="tab" draggable={false}>
            <Icon name={icon} size={22} />
            <span>{name}</span>
            {to === '/downloads' && active > 0 && <small>{active}</small>}
          </NavLink>
        ))}
      </nav>
    </div>
  )
}

let announced = ''

/** Один раз говорит, что обновление скачано. В плеере молчит: он не внутри `Shell`. */
function useUpdateNews() {
  const { state } = useUpdate()
  const toast = useToast()
  const ready = state?.kind === 'ready' ? state.version : ''
  useEffect(() => {
    if (!ready || announced === ready) return
    announced = ready
    toast(`AnimeBox ${ready} скачан. Перезапустить можно в настройках`)
  }, [ready, toast])
}

function Shell() {
  useUpdateNews()
  const { pathname } = useLocation()
  const navigate = useNavigate()
  useEffect(() => void window.scrollTo(0, 0), [pathname])
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.code !== 'Slash' || event.ctrlKey || event.altKey || event.target instanceof HTMLInputElement) return
      event.preventDefault()
      if (pathname !== '/search') navigate('/search')
      else document.querySelector<HTMLInputElement>('.search input')?.select()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [pathname, navigate])
  // У окна нет кнопок браузера, поэтому со вложенных страниц возвращаем сами.
  const nested = /^\/(title|library)\/./.test(pathname)
  return (
    <Stage>
      {nested && <IconButton className="back glass" icon="back" label="Назад" onClick={() => navigate(-1)} />}
      <main key={pathname} data-nested={nested}>
        <Outlet />
      </main>
      <Dock />
    </Stage>
  )
}

startPresses()
document.documentElement.dataset.solid = localStorage.getItem('solid') ?? 'false'

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ToastProvider>
      <JobsProvider>
        <HashRouter>
          <Presence />
          <RoomProvider>
            <PassDrop />
            <Routes>
              <Route path="/watch/:id/:number" element={<WatchPage />} />
              <Route element={<Shell />}>
                <Route index element={<HomePage />} />
                <Route path="/search" element={<SearchPage />} />
                <Route path="/title/:id" element={<TitlePage />} />
                <Route path="/lists" element={<ListsPage />} />
                <Route path="/together" element={<TogetherPage />} />
                <Route path="/library" element={<LibraryPage />} />
                <Route path="/library/:id" element={<SavedTitlePage />} />
                <Route path="/downloads" element={<DownloadsPage />} />
                <Route path="/settings" element={<SettingsPage />} />
              </Route>
            </Routes>
          </RoomProvider>
        </HashRouter>
      </JobsProvider>
    </ToastProvider>
  </StrictMode>,
)
