import { useToast, type AsyncState } from '../../app/state'
import { api, isAppError } from '../../services/api'
import type { NetworkSettings } from '../../services/types'
import { Masked } from '../../components/Masked'
import * as Icon from '../../components/Icons'
import { SyncSection } from './SyncSection'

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
          <form className="ctl" onSubmit={(e) => (e.preventDefault(), host.trim() && setHosts([...(network.data?.approvedHosts ?? []), host.trim()]))}>
            <input className="input" value={host} onChange={(e) => setHost(e.target.value)} placeholder="192.168.1.20:8096" style={{ width: 200 }} aria-label="Host to allow" />
            <button className="btn" disabled={!host.trim()}><Icon.Plus /> Allow</button>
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
