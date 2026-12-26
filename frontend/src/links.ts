export const titleLink = (id: string) => `/title/${encodeURIComponent(id)}`
export const savedLink = (id: string) => `/library/${encodeURIComponent(id)}`
export const watchLink = (id: string, number: number, voice?: string | null) =>
  `/watch/${encodeURIComponent(id)}/${number}${voice ? `?voice=${encodeURIComponent(voice)}` : ''}`
