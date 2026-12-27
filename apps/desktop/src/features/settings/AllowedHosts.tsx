import { Plus, Trash2 } from 'lucide-react'
import { useAsync, useToast } from '../../app/state'
import { useKiosk } from '../../app/kiosk'
import { api, isAppError } from '../../services/api'
import { hostOf } from '../../services/format'
import { Masked } from '../../components/Masked'
import { PinLockGate } from '../../components/PinLockGate'
import { TextField } from '../../components/controls'
import { BTN_GLASS_SM } from '../../components/glass'
import { Group, Row } from './rows'

export function AllowedHosts({ host, setHost }: { host: string; setHost: (h: string) => void }) {
  const toast = useToast()
  const kiosk = useKiosk()
  const locked = Boolean(kiosk.lock?.enabled && !kiosk.lock.unlocked)
  const network = useAsync(() => (locked ? Promise.resolve(null) : api.network()), [locked])

  if (locked) {
    return <PinLockGate area="Allowed local hosts" />
  }
  // `added`: the change came from the add box, so empty it. Removing a host leaves what is being typed alone.
  const setHosts = async (hosts: string[], added = false) => {
    try {
      network.setData(await api.setApprovedHosts(hosts))
      if (added) setHost('')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not save')
    }
  }

  const addHost = () => {
    // Without the saved list in hand, saving would replace it with just this one.
    if (!network.data) return
    const next = hostOf(host) ?? host.trim()
    if (!next) return
    const existing = network.data.approvedHosts
    if (existing.some((h) => h.toLowerCase() === next.toLowerCase())) {
      setHost('')
      return
    }
    void setHosts([...existing, next], true)
  }

  return (
    <Group title="Network">
      <Row top label="Allowed local hosts" help="Extensions and sources on loopback or private addresses are blocked unless listed here. Cloud metadata addresses are always blocked.">
        <form className="flex items-center gap-2" onSubmit={(e) => (e.preventDefault(), addHost())}>
          <TextField value={host} onChange={(e) => setHost(e.target.value)} placeholder="192.168.1.20:8096" aria-label="Host to allow" disabled={!network.data} className="w-48" />
          <button data-nav className={BTN_GLASS_SM} disabled={!network.data || !host.trim()}>
            <Plus className="h-4 w-4" aria-hidden="true" /> Allow
          </button>
        </form>
      </Row>
      <div className="px-4 pb-3">
        {network.data?.approvedHosts.length === 0 && <p className="text-xs text-muted">No local hosts allowed</p>}
        {!!network.data?.approvedHosts.length && (
          <ul className="divide-y divide-white/[0.06] overflow-hidden rounded-lg border border-white/[0.08]">
            {network.data.approvedHosts.map((h) => (
              <li key={h} className="flex items-center justify-between gap-3 px-3 py-1 text-xs text-mist">
                <Masked value={h} />
                <button
                  type="button"
                  data-nav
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
  )
}
