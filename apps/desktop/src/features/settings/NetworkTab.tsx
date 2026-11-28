import { useToast, type AsyncState } from '../../app/state'
import { api, isAppError } from '../../services/api'
import type { NetworkSettings } from '../../services/types'
import { Masked } from '../../components/Masked'
import * as Icon from '../../components/Icons'
import { SyncSection } from './SyncSection'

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

      <div className="card set-group">
        <h2>Network</h2>
        <div className="set-row" style={{ alignItems: 'flex-start' }}>
          <div>
            <div className="label">Allowed local hosts</div>
            <div className="help">Add-ons and sources on loopback or private addresses are blocked unless listed here. Cloud metadata addresses are always blocked.</div>
          </div>
          <form className="ctl" onSubmit={(e) => (e.preventDefault(), addHost())}>
            <input className="input" value={host} onChange={(e) => setHost(e.target.value)} placeholder="192.168.1.20:8096" style={{ width: 200 }} aria-label="Host to allow" disabled={!network.data} />
            <button className="btn" disabled={!network.data || !host.trim()}><Icon.Plus /> Allow</button>
          </form>
        </div>
        <div className="hosts">
          {network.data?.approvedHosts.length === 0 && <span className="faint" style={{ fontSize: 13 }}>No local hosts allowed.</span>}
          {network.data?.approvedHosts.map((h) => (
            <div key={h} className="host">
              <Masked value={h} />
              <button className="icon-btn" onClick={() => setHosts(network.data!.approvedHosts.filter((x) => x !== h))} aria-label="Remove this host"><Icon.Trash /></button>
            </div>
          ))}
        </div>
      </div>
    </>
  )
}
