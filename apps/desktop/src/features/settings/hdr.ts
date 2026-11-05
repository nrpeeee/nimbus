import type { DisplayHdr } from '../../services/types'

/**
 * What to tell the user about "HDR output". `null` means nothing to say: it's off, Windows couldn't tell us
 * anything, or the display is ready. With several displays, `display` is true if any one qualifies.
 */
export function hdrWarning(outputOn: boolean, display: DisplayHdr | null | undefined): string | null {
  if (!outputOn || !display || display.enabled) return null
  if (!display.supported) {
    return "Windows says your display can't show HDR, so HDR output would only wash the picture out. Leave this off, or connect an HDR screen."
  }
  return 'Windows HDR is turned off for your display, so HDR output would look washed out. Turn it on in Windows: Settings → System → Display → HDR.'
}

/**
 * One line saying what Windows reports, so the answer is visible even when nothing is wrong. `undefined` means the
 * check is still running (say nothing); `null` means it ran but Windows gave no answer.
 */
export function hdrStatus(display: DisplayHdr | null | undefined): string | null {
  if (display === undefined) return null
  if (display === null) return "Couldn't read your display's HDR state from Windows."
  if (!display.supported) return "Windows reports: your display doesn't support HDR."
  return display.enabled ? 'Windows reports: HDR is on for your display.' : 'Windows reports: HDR is off for your display.'
}
