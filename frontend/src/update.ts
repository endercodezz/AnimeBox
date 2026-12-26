import { useEffect, useState } from 'react'
import { api, onUpdate, type UpdateState } from './api'

/** Версия программы и что с обновлением. `state: null` — эта сборка сама не обновляется. */
export function useUpdate(): { version: string; state: UpdateState | null } {
  const [version, setVersion] = useState('')
  const [state, setState] = useState<UpdateState | null>(null)
  useEffect(() => {
    let heard = false
    const stop = onUpdate((next) => {
      heard = true
      setState(next)
    })
    api.program().then(
      (program) => {
        setVersion(program.version)
        // Событие могло прийти раньше ответа, и оно свежее.
        if (!heard) setState(program.update)
      },
      () => {},
    )
    return stop
  }, [])
  return { version, state }
}
