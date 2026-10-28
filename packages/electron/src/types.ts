// ABOUTME: Shared TypeScript types for the @glitch-spot/electron SDK.
// ABOUTME: GlitchSnapshot is the SDK's own shape; it is not the standalone app's snapshot schema.

/** How a redaction covers its region. `branded` is the "Mosaic" style of the standalone app. */
export const REDACTION_STYLES = ['solid', 'pixelated', 'branded'] as const
export type RedactionStyle = (typeof REDACTION_STYLES)[number]
export const DEFAULT_REDACTION_STYLE: RedactionStyle = 'pixelated'

export function isRedactionStyle(value: unknown): value is RedactionStyle {
  return (REDACTION_STYLES as readonly unknown[]).includes(value)
}

export interface GlitchSnapshot {
  id: string
  created_at: string
  mode: 'frozen'
  annotations: Annotation[]
  context: {
    screen: { width: number; height: number; scale_factor: number }
    os: { platform: string; version: string }
    app: {
      name: string
      version: string
      metadata?: Record<string, unknown>
    }
  }
  images: {
    clean_base64: string
    annotated_base64: string
  }
}

export interface Annotation {
  id: string
  shape: 'rect'
  coords: { x: number; y: number; w: number; h: number }
  note: string
  label: string
}

export interface AnnotationPayload {
  id: string
  x: number
  y: number
  w: number
  h: number
  note: string
  kind: 'annotation' | 'redaction'
}

export interface GlitchSpotConfig {
  hotkey?: string
  onSnapshot: (snapshot: GlitchSnapshot) => void | Promise<void>
  metadata?: () => Record<string, unknown>
  /** The redaction style that the overlay starts with. Defaults to `pixelated`. */
  redactionStyle?: RedactionStyle
}

export interface GlitchSpotInstance {
  open(): void
  stop(): void
}

export interface GlitchSpotNativeBridge {
  onFrame(cb: (base64Png: string) => void): void
  offFrame(cb: (base64Png: string) => void): void
  saveSnapshot(annotations: AnnotationPayload[], cleanBase64: string, annotatedBase64: string): void
  cancel(): void
  /** The host's redaction style. Validate the value: it crosses an IPC boundary. */
  getRedactionStyle(): Promise<unknown>
}
