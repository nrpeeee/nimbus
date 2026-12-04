import { Plus, Trash2 } from 'lucide-react'
import { useToast, type AsyncState } from '../../app/state'
import { api, isAppError } from '../../services/api'
import type { NetworkSettings } from '../../services/types'
import { Masked } from '../../components/Masked'
import { TextField } from '../../components/controls'
import { BTN_GLASS_SM } from '../../components/glass'
import { SyncSection } from './SyncSection'
import { Group, Row } from './rows'

/** `host:port` of what was typed or pasted (a whole link works too), the form the list keeps. */
function normalizeHost(raw: string): string {
  const trimmed = raw.trim()
  try {
    return new URL(trimmed.includes('://') ? trimmed.replace(/^stremio:\/\//i, 'https://') : `https://${trimmed}`).host || trimmed
  } catch {
    return trimmed
  }
}

export function NetworkTab({ network, host, setHost }: {
  network: AsyncState<NetworkSettings>
  /** What's typed in the add-a-host box (kept by the page, so it survives looking at another tab). */
  host: string
  setHost: (h: string) => void
}) {
  const toast = useToast()
  const setHosts = async (hosts: string[]) => {
    try {
      network.setData(await api.setApprovedHosts(hosts))
      setHost('')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not save')
    }
  }

  const addHost = () => {
    // Without the saved list in hand, saving would replace it with just this one.
    if (!network.data) return
    const next = normalizeHost(host)
    if (!next) return
    const existing = network.data.approvedHosts
    if (existing.some((h) => h.toLowerCase() === next.toLowerCase())) {
      setHost('')
      return
    }
    void setHosts([...existing, next])
  }

  return (
    <>
      <SyncSection />

      <Group title="Network">
        <Row top label="Allowed local hosts" help="Extensions and sources on loopback or private addresses are blocked unless listed here. Cloud metadata addresses are always blocked.">
          <form className="flex items-center gap-2" onSubmit={(e) => (e.preventDefault(), addHost())}>
            <TextField value={host} onChange={(e) => setHost(e.target.value)} placeholder="192.168.1.20:8096" aria-label="Host to allow" disabled={!network.data} className="w-48 text-xs" />
            <button className={BTN_GLASS_SM} disabled={!network.data || !host.trim()}>
              <Plus className="h-3.5 w-3.5" aria-hidden="true" /> Allow
            </button>
          </form>
        </Row>
        <div className="px-5 pb-5 pt-1">
          {network.data?.approvedHosts.length === 0 && <p className="text-xs text-faint">No local hosts allowed.</p>}
          {!!network.data?.approvedHosts.length && (
            <ul className="divide-y divide-white/[0.06] overflow-hidden rounded-xl border border-white/[0.08]">
              {network.data.approvedHosts.map((h) => (
                <li key={h} className="flex items-center justify-between gap-3 px-4 py-2.5 text-xs text-mist">
                  <Masked value={h} />
                  <button
                    type="button"
                    onClick={() => setHosts(network.data!.approvedHosts.filter((x) => x !== h))}
                    aria-label="Remove this host"
                    className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.08] hover:text-danger nimbus-focus"
                  >
                    <Trash2 className="h-4 w-4" aria-hidden="true" />
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </Group>
    </>
  )
}
