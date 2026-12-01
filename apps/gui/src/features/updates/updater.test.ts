import { describe, expect, it, vi } from 'vitest'
import { installsUnattended } from './updater'

const getBundleType = vi.fn()
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true }))
vi.mock('@tauri-apps/api/app', () => ({ getBundleType: () => getBundleType() as Promise<string> }))

describe('installsUnattended', () => {
  it.each(['deb', 'rpm', 'msi'])('is not for a .%s, whose install asks for permission', async (kind) => {
    getBundleType.mockResolvedValue(kind)
    expect(await installsUnattended()).toBe(false)
  })

  it.each(['nsis', 'appimage', 'app'])('is for %s', async (kind) => {
    getBundleType.mockResolvedValue(kind)
    expect(await installsUnattended()).toBe(true)
  })
})
