/** Просьбы ИИ-агента к интерфейсу. Плеер, лобби и страницы живут на экране, поэтому агент действует через них, как человек. */
import { useEffect, useRef } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { api, message, onAgent } from './api'
import { savedLink, titleLink, watchLink } from './links'
import { savedTheme, setGlass, setTheme, solidDock, type Theme } from './theme'

// Что внутри просьбы, знают только `mcp/tools.rs` и сам обработчик.
// oxlint-disable-next-line typescript/no-explicit-any
type Act = (args: any) => unknown
type Acts = Record<string, Act>

const acts = new Map<string, Act>()

/** Пока компонент на экране, просьбы с этими именами выполняет он. */
export function useAgent(own: Acts) {
  const latest = useRef(own)
  useEffect(() => {
    latest.current = own
  })
  const names = Object.keys(own).join()
  useEffect(() => {
    const added = names.split(',').map((name) => [name, (args: unknown) => latest.current[name](args)] as const)
    for (const [name, act] of added) acts.set(name, act)
    return () => {
      for (const [name, act] of added) if (acts.get(name) === act) acts.delete(name)
    }
  }, [names])
}

export async function perform(action: string, args: unknown): Promise<unknown> {
  const act = acts.get(action)
  if (!act) throw new Error('Плеер закрыт: сначала включите серию')
  return (await act(args)) ?? null
}

export function Agent() {
  const navigate = useNavigate()
  const { pathname } = useLocation()
  useAgent({
    go: ({ path, title, saved }: { path?: string; title?: string; saved?: string }) => navigate(path ?? (title ? titleLink(title) : savedLink(saved!)), { replace: pathname.startsWith('/watch/') }),
    watch: ({ id, number, voice }: { id: string; number: number; voice: string | null }) => {
      const same = pathname === watchLink(id, number) && (!voice || new URLSearchParams(location.hash.split('?')[1]).get('voice') === voice)
      if (same && acts.has('again')) return perform('again', null)
      return navigate(watchLink(id, number, voice), { replace: pathname.startsWith('/watch/') })
    },
    look: () => ({ theme: savedTheme(), glass: !solidDock() }),
    setLook: ({ theme, glass }: { theme: Theme | null; glass: boolean | null }) => {
      if (theme) setTheme(theme)
      if (glass !== null) setGlass(glass)
    },
  })
  useEffect(
    () =>
      onAgent(({ id, action, args }) => {
        perform(action, args).then(
          (value) => api.agentAnswer(id, value, null),
          (error) => api.agentAnswer(id, null, message(error)),
        ).catch((error) => console.warn('ответ агенту:', error))
      }),
    [],
  )
  return null
}
