// ABOUTME: Tests for the overlay BrowserWindow preload script.
// ABOUTME: Verifies that the bridge API is exposed with the expected shape.
import { describe, it, expect, vi, beforeEach } from 'vitest'

const mockContextBridge = { exposeInMainWorld: vi.fn() }
const mockIpcRenderer = {
  on: vi.fn(),
  removeListener: vi.fn(),
  send: vi.fn(),
  invoke: vi.fn(),
}

function frameListener(): (event: unknown, data: unknown) => void {
  return mockIpcRenderer.on.mock.calls.find(
    (call) => call[0] === 'glitch-spot:frame',
  )?.[1] as (event: unknown, data: unknown) => void
}

vi.mock('electron', () => ({
  contextBridge: mockContextBridge,
  ipcRenderer: mockIpcRenderer,
}))

beforeEach(() => {
  vi.clearAllMocks()
  vi.resetModules()
})

describe('overlay-preload', () => {
  it('exposes glitchSpotBridge with the required methods', async () => {
    await import('../src/overlay-preload')
    expect(mockContextBridge.exposeInMainWorld).toHaveBeenCalledWith(
      'glitchSpotBridge',
      expect.objectContaining({
        onFrame: expect.any(Function),
        offFrame: expect.any(Function),
        saveSnapshot: expect.any(Function),
        cancel: expect.any(Function),
        getRedactionStyle: expect.any(Function),
      }),
    )
  })

  it('onFrame delivers each frame that arrives over IPC to the handler', async () => {
    await import('../src/overlay-preload')
    const bridge = mockContextBridge.exposeInMainWorld.mock.calls[0][1]
    const cb = vi.fn()
    bridge.onFrame(cb)
    frameListener()(null, 'base64data')
    expect(cb).toHaveBeenCalledWith('base64data')
  })

  it('drops an empty or non-string frame', async () => {
    await import('../src/overlay-preload')
    const bridge = mockContextBridge.exposeInMainWorld.mock.calls[0][1]
    const cb = vi.fn()
    bridge.onFrame(cb)
    frameListener()(null, '')
    frameListener()(null, 42)
    expect(cb).not.toHaveBeenCalled()
  })

  it('getRedactionStyle asks the main process for the host style', async () => {
    mockIpcRenderer.invoke.mockResolvedValue('solid')
    await import('../src/overlay-preload')
    const bridge = mockContextBridge.exposeInMainWorld.mock.calls[0][1]
    await expect(bridge.getRedactionStyle()).resolves.toBe('solid')
    expect(mockIpcRenderer.invoke).toHaveBeenCalledWith('glitch-spot:redaction-style')
  })

  it('cancel sends glitch-spot:cancel IPC', async () => {
    await import('../src/overlay-preload')
    const bridge = mockContextBridge.exposeInMainWorld.mock.calls[0][1]
    bridge.cancel()
    expect(mockIpcRenderer.send).toHaveBeenCalledWith('glitch-spot:cancel')
  })

  it('offFrame removes a handler so it no longer receives frames', async () => {
    await import('../src/overlay-preload')
    const bridge = mockContextBridge.exposeInMainWorld.mock.calls[0][1]
    const cb = vi.fn()

    bridge.onFrame(cb)

    // Simulate a frame arriving — cb should fire
    frameListener()(null, 'base64data')
    expect(cb).toHaveBeenCalledTimes(1)

    // Remove handler
    bridge.offFrame(cb)

    // Simulate another frame — cb should NOT fire
    frameListener()(null, 'base64data2')
    expect(cb).toHaveBeenCalledTimes(1) // still 1, not 2
  })
})
