/** Тема окна. Плеер тёмный всегда: это решает style.css. */
import { inApp } from './api'

export type Theme = 'system' | 'light' | 'dark'

const light = window.matchMedia('(prefers-color-scheme: light)')

export function savedTheme(): Theme {
  const saved = localStorage.getItem('theme')
  return saved === 'light' || saved === 'dark' ? saved : 'system'
}

function paint() {
  const theme = savedTheme()
  document.documentElement.dataset.theme = theme === 'system' ? (light.matches ? 'light' : 'dark') : theme
}

/** Рамку окна рисует система, поэтому о выборе говорим и ей. */
async function paintFrame() {
  if (!inApp) return
  const { getCurrentWindow } = await import('@tauri-apps/api/window')
  const theme = savedTheme()
  await getCurrentWindow().setTheme(theme === 'system' ? null : theme)
}

function apply() {
  paint()
  paintFrame().catch((error) => console.warn('рамка окна:', error))
}

export function setTheme(theme: Theme) {
  localStorage.setItem('theme', theme)
  apply()
}

/** Сплошная панель внизу вместо стеклянной: легче видеокарте. */
export const solidDock = () => localStorage.getItem('solid') === 'true'

export function setGlass(glass: boolean) {
  localStorage.setItem('solid', String(!glass))
  document.documentElement.dataset.solid = String(!glass)
}

export function startTheme() {
  document.documentElement.dataset.solid = String(solidDock())
  apply()
  light.addEventListener('change', paint)
}
