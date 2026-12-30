import { licenses } from '@/lib/licenses'

export const dynamic = 'force-static'

const RULE = '='.repeat(80)

/** /licenses.txt: the full text of every license named on /licenses/, each once. */
export async function GET() {
  const { copied, npm, web, desktop } = await licenses()
  const texts = new Map<string, { text: string; users: Set<string> }>()
  for (const { text, users } of [
    ...copied.map(({ name, text }) => ({ text, users: [name] })),
    ...npm.texts,
    ...web.texts,
    ...desktop.texts,
  ]) {
    const key = text.replace(/\s+/g, ' ')
    const entry = texts.get(key) ?? { text, users: new Set() }
    for (const user of users) entry.users.add(user)
    texts.set(key, entry)
  }
  const body = [...texts.values()].map(
    ({ text, users }) =>
      `${RULE}\n${[...users].join(', ')}\n${RULE}\n\n${text}\n`,
  )
  return new Response(body.join('\n'), {
    headers: { 'content-type': 'text/plain; charset=utf-8' },
  })
}
