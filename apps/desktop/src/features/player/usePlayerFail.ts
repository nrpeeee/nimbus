import { useCallback } from 'react'
import { useToast } from '../../app/state'

/** Toast a player command that failed. Stable, because the cast menu searches again whenever it changes. */
export function usePlayerFail() {
  const toast = useToast()
  return useCallback((e: unknown) => toast('error', (e as { message?: string })?.message ?? 'Player command failed'), [toast])
}
