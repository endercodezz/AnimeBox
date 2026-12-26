import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'
import { api, onCore, type Job } from './api'

type Jobs = { jobs: Job[]; reload: () => void; libraryTurn: number }
const Context = createContext<Jobs>({ jobs: [], reload: () => {}, libraryTurn: 0 })

/** Очередь загрузок, общая для всех экранов. */
export function JobsProvider({ children }: { children: ReactNode }) {
  const [jobs, setJobs] = useState<Job[]>([])
  const [libraryTurn, setLibraryTurn] = useState(0)
  const reload = useCallback(() => void api.jobs().then(setJobs, () => {}), [])
  useEffect(() => {
    const stop = onCore((event) => {
      if (event.kind === 'libraryChanged') setLibraryTurn((turn) => turn + 1)
      else if (event.kind === 'jobRemoved') setJobs((old) => old.filter((job) => job.id !== event.id))
      else
        setJobs((old) =>
          old.some((job) => job.id === event.job.id)
            ? old.map((job) => (job.id === event.job.id ? event.job : job))
            : [...old.filter((job) => job.title_id !== event.job.title_id || job.number !== event.job.number), event.job],
        )
    })
    reload()
    return stop
  }, [reload])
  const value = useMemo(() => ({ jobs, reload, libraryTurn }), [jobs, reload, libraryTurn])
  return <Context.Provider value={value}>{children}</Context.Provider>
}

export const useJobs = () => useContext(Context)
