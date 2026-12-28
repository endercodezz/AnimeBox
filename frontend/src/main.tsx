import '@fontsource-variable/onest/wght.css'
import '@fontsource-variable/geologica/wght.css'
import { StrictMode, useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { HashRouter, NavLink, Outlet, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import './style.css'
import { Agent, useAgent } from './agent'
import { JobsProvider, useJobs } from './jobs'
import { startPresses, useDrop, useLens } from './liquid'
import { NewVersion, WhatsNew } from './news'
import { Knocks } from './nearby'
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
import { startTheme } from './theme'
import { Icon, IconButton, ToastProvider, type IconName } from './ui'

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
  const { box, drop } = useDrop<HTMLDivElement>(`${pathname} ${active}`)
  const glass = useRef<HTMLElement>(null)
  useLens(glass)
  return (
    <div className="dock-place">
      <nav ref={glass} className="dock glass" aria-label="Разделы">
        <div ref={box} className="slots">
          <i ref={drop} className="drop" />
          {sections.map(({ to, name, icon }) => (
            <NavLink key={to} to={to} end={to === '/'} className="tab" draggable={false}>
              <Icon name={icon} size={22} />
              <span>{name}</span>
              {to === '/downloads' && active > 0 && <small>{active}</small>}
            </NavLink>
          ))}
        </div>
      </nav>
    </div>
  )
}

function Shell() {
  const { pathname } = useLocation()
  const navigate = useNavigate()
  useEffect(() => void window.scrollTo(0, 0), [pathname])
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.code !== 'Slash' || event.ctrlKey || event.altKey || event.target instanceof HTMLInputElement) return
      if (document.querySelector('dialog[open]')) return
      event.preventDefault()
      if (pathname !== '/search') navigate('/search')
      else document.querySelector<HTMLInputElement>('.search input')?.select()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [pathname, navigate])
  // Агент поменял данные: страница открывается заново. Поиск он не меняет, а запрос человека пропал бы.
  const [turn, setTurn] = useState(0)
  useAgent({ refresh: () => (pathname === '/search' ? undefined : setTurn((turn) => turn + 1)) })
  // У окна нет кнопок браузера, поэтому со вложенных страниц возвращаем сами.
  const nested = /^\/(title|library)\/./.test(pathname)
  return (
    <>
      {nested && <IconButton className="back glass" icon="back" label="Назад" onClick={() => navigate(-1)} />}
      <main key={`${pathname}#${turn}`} data-nested={nested}>
        <Outlet />
      </main>
      <Dock />
      <NewVersion />
      <WhatsNew />
    </>
  )
}

startPresses()
startTheme()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ToastProvider>
      <JobsProvider>
        <HashRouter>
          <Presence />
          <Agent />
          <RoomProvider>
            <PassDrop />
            <Knocks />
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
