export const titleLink = (id: string) => `/title/${encodeURIComponent(id)}`
export const savedLink = (id: string) => `/library/${encodeURIComponent(id)}`
/** Лобби сразу с выбором другого аниме. */
export const chooseLink = '/together?choose='
export const watchLink = (id: string, number: number, voice?: string | null) =>
  `/watch/${encodeURIComponent(id)}/${number}${voice ? `?voice=${encodeURIComponent(voice)}` : ''}`
