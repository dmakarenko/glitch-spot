// ABOUTME: Unit tests for the overlay bridge factory and the Electron save path.
// ABOUTME: Verifies createBridge() picks the right bridge and the redaction style reaches redactClean.
import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { GlitchSpotNativeBridge, RedactionStyle } from '../../packages/electron/src/types'

const annotate = vi.hoisted(() => ({ redactClean: vi.fn(), renderAnnotated: vi.fn() }))
vi.mock('./annotate', () => annotate)

const ORIGINAL_B64 = btoa('original')
const REDACTED_B64 = btoa('redacted')

beforeEach(() => {
  delete window.__TAURI__
  delete window.glitchSpotBridge
  vi.clearAllMocks()
  let blobs = 0
  // jsdom implements neither, and the bridge turns base64 frames into blob URLs.
  URL.createObjectURL = vi.fn(() => `blob:${++blobs}`)
  URL.revokeObjectURL = vi.fn()
  annotate.redactClean.mockResolvedValue(REDACTED_B64)
  annotate.renderAnnotated.mockResolvedValue(btoa('annotated'))
})

function nativeBridge(hostStyle: unknown = 'pixelated'): GlitchSpotNativeBridge & {
  sendFrame: (b64: string) => void
} {
  let frameHandler: ((b64: string) => void) | null = null
  return {
    onFrame: vi.fn((cb) => { frameHandler = cb }),
    offFrame: vi.fn(),
    saveSnapshot: vi.fn(),
    cancel: vi.fn(),
    getRedactionStyle: vi.fn().mockResolvedValue(hostStyle),
    sendFrame: (b64: string) => frameHandler?.(b64),
  }
}

async function electronBridgeWithFrame(native: ReturnType<typeof nativeBridge>) {
  window.glitchSpotBridge = native
  const { createBridge } = await import('./bridge')
  const bridge = createBridge()
  await bridge.onFrame(() => {})
  native.sendFrame(ORIGINAL_B64)
  return bridge
}

const redaction = { id: 'r', x: 0, y: 0, w: 10, h: 10, note: '', kind: 'redaction' as const }

describe('TauriBridge clipboard format', () => {
  it('exposes getClipboardFormat', async () => {
    const { createBridge } = await import('./bridge')
    const bridge = createBridge()
    expect(typeof bridge.getClipboardFormat).toBe('function')
  })

  it('exposes setClipboardFormat', async () => {
    const { createBridge } = await import('./bridge')
    const bridge = createBridge()
    expect(typeof bridge.setClipboardFormat).toBe('function')
  })
})

describe('ElectronBridge clipboard format', () => {
  it('getClipboardFormat resolves to prompt', async () => {
    window.glitchSpotBridge = nativeBridge()
    const { createBridge } = await import('./bridge')
    const bridge = createBridge()
    await expect(bridge.getClipboardFormat()).resolves.toBe('prompt')
  })

  it('setClipboardFormat resolves without throwing', async () => {
    window.glitchSpotBridge = nativeBridge()
    const { createBridge } = await import('./bridge')
    const bridge = createBridge()
    await expect(bridge.setClipboardFormat('image')).resolves.toBeUndefined()
  })
})

describe('ElectronBridge redaction style', () => {
  it.each<RedactionStyle>(['solid', 'pixelated', 'branded'])(
    'bakes the %s style that the host set',
    async (style) => {
      const bridge = await electronBridgeWithFrame(nativeBridge(style))
      await bridge.saveSnapshot('frozen', [redaction])
      expect(annotate.redactClean).toHaveBeenCalledTimes(1)
      expect(annotate.redactClean.mock.calls[0][3]).toBe(style)
    },
  )

  it('bakes the style that the user selected in the toolbar over the host default', async () => {
    const bridge = await electronBridgeWithFrame(nativeBridge('branded'))
    await bridge.setRedactionStyle('solid')
    await expect(bridge.getRedactionStyle()).resolves.toBe('solid')
    await bridge.saveSnapshot('frozen', [redaction])
    expect(annotate.redactClean.mock.calls[0][3]).toBe('solid')
  })

  it('falls back to pixelated when the host sends an unknown style', async () => {
    const bridge = await electronBridgeWithFrame(nativeBridge('blur'))
    await expect(bridge.getRedactionStyle()).resolves.toBe('pixelated')
  })

  it('redacts the clean frame first and derives the annotated image from the redacted one', async () => {
    const native = nativeBridge('solid')
    const bridge = await electronBridgeWithFrame(native)
    await bridge.saveSnapshot('frozen', [redaction])

    const [cleanUrl] = annotate.redactClean.mock.calls[0]
    const [annotatedSourceUrl] = annotate.renderAnnotated.mock.calls[0]
    expect(annotate.redactClean.mock.invocationCallOrder[0])
      .toBeLessThan(annotate.renderAnnotated.mock.invocationCallOrder[0])
    // blob:1 holds the original frame, blob:2 the redacted clean image.
    expect(cleanUrl).toBe('blob:1')
    expect(annotatedSourceUrl).toBe('blob:2')
    expect(native.saveSnapshot).toHaveBeenCalledWith([redaction], REDACTED_B64, btoa('annotated'))
  })
})

describe('createBridge', () => {
  it('returns TauriBridge when neither __TAURI__ nor glitchSpotBridge is set (Tauri 2 default)', async () => {
    // Tauri 2 does not set window.__TAURI__ unless withGlobalTauri is enabled
    const { createBridge } = await import('./bridge')
    const bridge = createBridge()
    expect(bridge.constructor.name).toBe('TauriBridge')
  })

  it('returns TauriBridge when __TAURI__ is present (Tauri 1 / withGlobalTauri)', async () => {
    window.__TAURI__ = {}
    const { createBridge } = await import('./bridge')
    const bridge = createBridge()
    expect(bridge.constructor.name).toBe('TauriBridge')
  })

  it('returns ElectronBridge when glitchSpotBridge is present', async () => {
    window.glitchSpotBridge = nativeBridge()
    const { createBridge } = await import('./bridge')
    const bridge = createBridge()
    expect(bridge.constructor.name).toBe('ElectronBridge')
  })
})
