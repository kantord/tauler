import { defineConfig } from '@playwright/test'
import base from './playwright.config'

const server = base.webServer as { command: string }

export default defineConfig({
  ...base,
  use: { ...base.use, baseURL: 'http://127.0.0.1:4327' },
  webServer: {
    ...base.webServer,
    command: server.command.replace('4321', '4327'),
    url: 'http://127.0.0.1:4327',
  },
})
