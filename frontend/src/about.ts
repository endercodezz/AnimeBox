import { blocksOf, type Block } from './update'

export type Project = { name: string; blocks: Block[] }

/** Разделы THIRD_PARTY.md. Строка таблицы «проект, лицензия, зачем» становится пунктом. */
export function projectsOf(markdown: string): Project[] {
  const sections = markdown.replaceAll('\r\n', '\n').split(/^## /m).slice(1)
  return sections.map((section) => {
    const [name, ...lines] = section.trimEnd().split('\n')
    return { name, blocks: blocksOf(lines.filter((_, index) => !isTableHead(lines, index)).map(row)) }
  })
}

const isLine = (line = '') => /^\|[-|]+\|$/.test(line)
const isTableHead = (lines: string[], index: number) => isLine(lines[index]) || isLine(lines[index + 1])

function row(line: string): string {
  if (!line.startsWith('|')) return line
  const [project, license, purpose] = line.slice(1, -1).split('|').map((cell) => cell.trim())
  return `- ${project}: ${license}. ${purpose}`
}

/** Тексты лежат внутри программы: их видно и без интернета. */
export async function licenses(): Promise<{ own: string; anicli: string; projects: Project[] }> {
  const [own, anicli, others] = await Promise.all([
    import('../../LICENSE?raw'),
    import('../../crates/anicli/LICENSE?raw'),
    import('../../THIRD_PARTY.md?raw'),
  ])
  return { own: own.default, anicli: anicli.default, projects: projectsOf(others.default) }
}
