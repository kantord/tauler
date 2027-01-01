import { readFile } from 'node:fs/promises'
import { join } from 'node:path'

export type Licensed = {
  name: string
  version?: string
  license: string
  url: string
}
type LicenseText = { text: string; users: string[] }
type Licenses = {
  copied: (Licensed & { use: string; text: string })[]
  npm: { packages: Licensed[]; texts: LicenseText[] }
  web: { crates: Licensed[]; texts: LicenseText[] }
  desktop: { crates: Licensed[]; texts: LicenseText[] }
}

/** What scripts/licenses.mjs collected when `just docs` ran. */
export async function licenses(): Promise<Licenses> {
  const file = join(process.cwd(), '.tauler', 'licenses.json')
  try {
    return JSON.parse(await readFile(file, 'utf8'))
  } catch (cause) {
    throw new Error(`${file} is missing: run \`just docs\` first`, { cause })
  }
}
