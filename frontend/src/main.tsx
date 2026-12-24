import '@fontsource-variable/sofia-sans/wght.css'
import '@fontsource-variable/sofia-sans-extra-condensed/wght.css'
import { StrictMode, useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { HashRouter, NavLink, Outlet, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import './style.css'
import { JobsProvider, useJobs } from './jobs'
import { DownloadsPage } from './pages/Downloads'
import { HomePage } from './pages/Home'
import { LibraryPage, SavedTitlePage } from './pages/Library'
import { ListsPage } from './pages/Lists'
import { SearchPage } from './pages/Search'
import { SettingsPage } from './pages/Settings'
import { TitlePage } from './pages/Title'
import { WatchPage } from './pages/Watch'
import { Stage } from './stage'
import { Icon, IconButton, ToastProvider } from './ui'

function SearchBox({ start }: { start: string }) {
  const [query, setQuery] = useState(start)
  const input = useRef<HTMLInputElement>(null)
  const navigate = useNavigate()
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.code !== 'Slash' || event.ctrlKey || event.altKey || event.target instanceof HTMLInputElement) return
      event.preventDefault()
      input.current?.select()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])
  return (
    <form
      className="search"
      role="search"
      onSubmit={(event) => {
        event.preventDefault()
        if (query.trim()) navigate(`/search?q=${encodeURIComponent(query.trim())}`)
      }}
    >
      <Icon name="search" />
      <input ref={input} value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Найти аниме" aria-label="Найти аниме" />
    </form>
  )
}

function Shell() {
  const { pathname, search } = useLocation()
  const active = useJobs().jobs.filter((job) => job.state === 'running' || job.state === 'queued').length
  const query = pathname === '/search' ? (new URLSearchParams(search).get('q') ?? '') : ''
  const navigate = useNavigate()
  const [scrolled, setScrolled] = useState(false)
  useEffect(() => void window.scrollTo(0, 0), [pathname])
  useEffect(() => {
    const onScroll = () => setScrolled(window.scrollY > 8)
    window.addEventListener('scroll', onScroll, { passive: true })
    return () => window.removeEventListener('scroll', onScroll)
  }, [])
  // У окна нет кнопок браузера, поэтому со вложенных страниц возвращаем сами.
  const nested = /^\/(title|library|search)(\/|$)/.test(pathname) && pathname !== '/library'
  return (
    <Stage>
      <header className="top" data-scrolled={scrolled}>
        <div className="top-side">
          {nested && (
            <div className="glass">
              <IconButton icon="back" label="Назад" onClick={() => navigate(-1)} />
            </div>
          )}
          <nav className="glass tabs" aria-label="Разделы">
            <NavLink to="/" end>
              Смотрю
            </NavLink>
            <NavLink to="/lists">Списки</NavLink>
            <NavLink to="/library">На диске</NavLink>
            <NavLink to="/downloads">
              Загрузки{active > 0 && <small>{active}</small>}
            </NavLink>
          </nav>
        </div>
        <div className="top-side">
          <div className="glass tools">
            <SearchBox key={query} start={query} />
          </div>
          <div className="glass">
            <NavLink className="icon-button" to="/settings" aria-label="Настройки" title="Настройки">
              <Icon name="settings" />
            </NavLink>
          </div>
        </div>
      </header>
      <main>
        <Outlet />
      </main>
    </Stage>
  )
}

document.documentElement.dataset.solid = localStorage.getItem('solid') ?? 'false'

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ToastProvider>
      <JobsProvider>
        <HashRouter>
          <Routes>
            <Route path="/watch/:id/:number" element={<WatchPage />} />
            <Route element={<Shell />}>
              <Route index element={<HomePage />} />
              <Route path="/search" element={<SearchPage />} />
              <Route path="/title/:id" element={<TitlePage />} />
              <Route path="/lists" element={<ListsPage />} />
              <Route path="/library" element={<LibraryPage />} />
              <Route path="/library/:id" element={<SavedTitlePage />} />
              <Route path="/downloads" element={<DownloadsPage />} />
              <Route path="/settings" element={<SettingsPage />} />
            </Route>
          </Routes>
        </HashRouter>
      </JobsProvider>
    </ToastProvider>
  </StrictMode>,
)
