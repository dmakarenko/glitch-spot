// ABOUTME: Unit tests for the GlitchSpot main-process SDK class.
// ABOUTME: Tests config validation and IPC wiring using Electron mocks.
import { describe, it, expect, vi, beforeEach } from 'vitest'

const mockGlobalShortcut = { register: vi.fn().mockReturnValue(true), unregister: vi.fn() }
const mockIpcMain = {
  on: vi.fn(),
  off: vi.fn(),
  handle: vi.fn(),
  removeHandler: vi.fn(),
  removeAllListeners: vi.fn(),
}

const makeWindow = () => ({
  getBounds: vi.fn().mockReturnValue({ x: 0, y: 0, width: 1440, height: 900 }),
  getContentBounds: vi.fn().mockReturnValue({ x: 0, y: 0, width: 1440, height: 900 }),
  webContents: {
    capturePage: vi.fn().mockResolvedValue({ toPNG: () => Buffer.from('fake-png') }),
    send: vi.fn(),
    on: vi.fn(),
  },
  on: vi.fn(),
  off: vi.fn(),
  loadFile: vi.fn().mockResolvedValue(undefined),
  show: vi.fn(),
  hide: vi.fn(),
  focus: vi.fn(),
  destroy: vi.fn(),
  isDestroyed: vi.fn().mockReturnValue(false),
  setBounds: vi.fn(),
})

let BrowserWindowConstructor: ReturnType<typeof vi.fn>

vi.mock('electron', () => {
  BrowserWindowConstructor = vi.fn().mockImplementation(function () { return makeWindow() })
  return {
    globalShortcut: mockGlobalShortcut,
    ipcMain: mockIpcMain,
    BrowserWindow: BrowserWindowConstructor,
    screen: {
      getDisplayMatching: vi.fn().mockReturnValue({ scaleFactor: 2 }),
    },
    app: { getName: vi.fn().mockReturnValue('TestApp'), getVersion: vi.fn().mockReturnValue('1.0.0') },
  }
})

beforeEach(() => {
  vi.clearAllMocks()
  vi.resetModules()
})

describe('GlitchSpot.init', () => {
  it('throws if onSnapshot is not provided', async () => {
    const { GlitchSpot } = await import('../src/main')
    const fakeApp = {} as Electron.App
    const fakeWindow = makeWindow() as unknown as Electron.BrowserWindow
    expect(() =>
      GlitchSpot.init(fakeApp, fakeWindow, {} as never),
    ).toThrow('onSnapshot is required')
  })

  it('registers a global shortcut when hotkey is provided', async () => {
    const { GlitchSpot } = await import('../src/main')
    const fakeApp = { getName: vi.fn().mockReturnValue('TestApp'), getVersion: vi.fn().mockReturnValue('1.0.0') } as unknown as Electron.App
    const fakeWindow = makeWindow() as unknown as Electron.BrowserWindow
    GlitchSpot.init(fakeApp, fakeWindow, {
      hotkey: 'Ctrl+Shift+G',
      onSnapshot: vi.fn(),
    })
    expect(mockGlobalShortcut.register).toHaveBeenCalledWith('Ctrl+Shift+G', expect.any(Function))
  })

  it('does not register a shortcut when hotkey is omitted', async () => {
    const { GlitchSpot } = await import('../src/main')
    const fakeApp = { getName: vi.fn().mockReturnValue('TestApp'), getVersion: vi.fn().mockReturnValue('1.0.0') } as unknown as Electron.App
    const fakeWindow = makeWindow() as unknown as Electron.BrowserWindow
    GlitchSpot.init(fakeApp, fakeWindow, { onSnapshot: vi.fn() })
    expect(mockGlobalShortcut.register).not.toHaveBeenCalled()
  })

  it('throws on an unknown redactionStyle', async () => {
    const { GlitchSpot } = await import('../src/main')
    const fakeWindow = makeWindow() as unknown as Electron.BrowserWindow
    expect(() =>
      GlitchSpot.init(fakeApp(), fakeWindow, { onSnapshot: vi.fn(), redactionStyle: 'blur' as never }),
    ).toThrow('unknown redactionStyle')
  })

  it('returns an instance with open() and stop()', async () => {
    const { GlitchSpot } = await import('../src/main')
    const fakeApp = { getName: vi.fn().mockReturnValue('TestApp'), getVersion: vi.fn().mockReturnValue('1.0.0') } as unknown as Electron.App
    const fakeWindow = makeWindow() as unknown as Electron.BrowserWindow
    const instance = GlitchSpot.init(fakeApp, fakeWindow, { onSnapshot: vi.fn() })
    expect(typeof instance.open).toBe('function')
    expect(typeof instance.stop).toBe('function')
  })
})

function fakeApp(): Electron.App {
  return { getName: vi.fn().mockReturnValue('TestApp'), getVersion: vi.fn().mockReturnValue('1.0.0') } as unknown as Electron.App
}

// The overlay is the first BrowserWindow that init() constructs.
function overlayWebContents(): unknown {
  return BrowserWindowConstructor.mock.results[0].value.webContents
}

function registered(mock: ReturnType<typeof vi.fn>, channel: string) {
  return mock.mock.calls.find((call) => call[0] === channel)?.[1]
}

describe('snapshot IPC', () => {
  const annotations = [
    { id: 'a', x: 1, y: 2, w: 3, h: 4, note: 'bug', kind: 'annotation' },
    { id: 'r', x: 5, y: 6, w: 7, h: 8, note: '', kind: 'redaction' },
  ]
  const payload = { annotations, cleanBase64: 'clean', annotatedBase64: 'annotated' }

  it('rejects a snapshot from a sender other than the overlay', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const { GlitchSpot } = await import('../src/main')
    const onSnapshot = vi.fn()
    GlitchSpot.init(fakeApp(), makeWindow() as unknown as Electron.BrowserWindow, { onSnapshot })
    await registered(mockIpcMain.on, 'glitch-spot:snapshot')({ sender: {} }, payload)
    expect(onSnapshot).not.toHaveBeenCalled()
    expect(warn).toHaveBeenCalledWith('[glitch-spot] Rejected snapshot IPC from unexpected sender')
    warn.mockRestore()
  })

  it('keeps redaction regions out of the snapshot annotations', async () => {
    const { GlitchSpot } = await import('../src/main')
    const onSnapshot = vi.fn()
    GlitchSpot.init(fakeApp(), makeWindow() as unknown as Electron.BrowserWindow, { onSnapshot })
    await registered(mockIpcMain.on, 'glitch-spot:snapshot')({ sender: overlayWebContents() }, payload)
    const snapshot = onSnapshot.mock.calls[0][0]
    expect(snapshot.annotations.map((a: { id: string }) => a.id)).toEqual(['a'])
    expect(snapshot.images.clean_base64).toBe('clean')
  })
})

describe('redaction style IPC', () => {
  it('answers the overlay with the style that the host set', async () => {
    const { GlitchSpot } = await import('../src/main')
    GlitchSpot.init(fakeApp(), makeWindow() as unknown as Electron.BrowserWindow, {
      onSnapshot: vi.fn(),
      redactionStyle: 'solid',
    })
    const handler = registered(mockIpcMain.handle, 'glitch-spot:redaction-style')
    expect(handler({ sender: overlayWebContents() })).toBe('solid')
  })

  it('defaults to pixelated when the host sets no style', async () => {
    const { GlitchSpot } = await import('../src/main')
    GlitchSpot.init(fakeApp(), makeWindow() as unknown as Electron.BrowserWindow, { onSnapshot: vi.fn() })
    const handler = registered(mockIpcMain.handle, 'glitch-spot:redaction-style')
    expect(handler({ sender: overlayWebContents() })).toBe('pixelated')
  })

  it('warns and answers the default to a sender other than the overlay', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    const { GlitchSpot } = await import('../src/main')
    GlitchSpot.init(fakeApp(), makeWindow() as unknown as Electron.BrowserWindow, {
      onSnapshot: vi.fn(),
      redactionStyle: 'solid',
    })
    const handler = registered(mockIpcMain.handle, 'glitch-spot:redaction-style')
    expect(handler({ sender: {} })).toBe('pixelated')
    expect(warn).toHaveBeenCalledWith('[glitch-spot] Rejected redaction-style IPC from unexpected sender')
    warn.mockRestore()
  })

  it('stop() removes the handler, so a second init can register it again', async () => {
    const { GlitchSpot } = await import('../src/main')
    const instance = GlitchSpot.init(fakeApp(), makeWindow() as unknown as Electron.BrowserWindow, { onSnapshot: vi.fn() })
    instance.stop()
    expect(mockIpcMain.removeHandler).toHaveBeenCalledWith('glitch-spot:redaction-style')
  })
})
