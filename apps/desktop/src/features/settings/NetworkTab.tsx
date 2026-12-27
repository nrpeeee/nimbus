import { Trash2 } from 'lucide-react'
import { useAsync, useToast } from '../../app/state'
import { useKiosk } from '../../app/kiosk'
import { api, isAppError } from '../../services/api'
import { PinLockGate } from '../../components/PinLockGate'
import { BTN_GLASS_SM } from '../../components/glass'
import { SyncSection } from './SyncSection'
import { Group, Row } from './rows'

function ConnectSection() {
  const toast = useToast()
  const status = useAsync(() => api.connectStatus().catch(() => null), [])
  const toggle = async () => {
    if (!status.data) return
    try {
      status.setData(await api.connectSetEnabled(!status.data.enabled))
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not update Nimbus Connect')
    }
  }
  const startPair = async () => {
    try {
      await api.connectPairStart()
      status.reload()
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not start pairing')
    }
  }
  const unpair = async (deviceId: string) => {
    try {
      await api.connectUnpair(deviceId)
      status.reload()
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not unpair device')
    }
  }
  const s = status.data
  if (!s) return null
  return (
    <Group title="Nimbus Connect">
      <Row label="Local & remote handoff" help="Discover nearby Nimbus screens over encrypted LAN mTLS (works offline) or via your sync server. Raw stream URLs are never sent.">
        <button type="button" data-nav className={BTN_GLASS_SM} onClick={() => void toggle()}>
          {s.enabled ? 'Turn off' : 'Turn on'}
        </button>
      </Row>
      {s.enabled && (
        <Row label="Pair a device" help="Show a one-time 6-digit code to pair a phone, laptop, or TV on your network.">
          <div className="flex items-center gap-3">
            {s.pairing && (
              <span className="rounded-lg border border-accent/40 bg-accent/10 px-2.5 py-1 font-mono text-sm font-semibold tracking-widest text-accent-soft">
                {s.pairing.code}
              </span>
            )}
            <button type="button" data-nav className={BTN_GLASS_SM} onClick={() => void startPair()}>
              {s.pairing ? 'New code' : 'Show code'}
            </button>
          </div>
        </Row>
      )}
      {s.pairedDevices.length > 0 && (
        <div className="px-4 pb-3">
          <ul className="divide-y divide-white/[0.06] overflow-hidden rounded-lg border border-white/[0.08]">
            {s.pairedDevices.map((d) => (
              <li key={d.deviceId} className="flex items-center justify-between gap-3 px-3 py-1.5 text-xs text-mist">
                <span>
                  <span className="font-medium text-pearl">{d.deviceName}</span> · {d.platform}
                </span>
                <button
                  type="button"
                  data-nav
                  onClick={() => void unpair(d.deviceId)}
                  aria-label={`Unpair ${d.deviceName}`}
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.08] hover:text-danger nimbus-focus"
                >
                  <Trash2 className="h-4 w-4" aria-hidden="true" />
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
    </Group>
  )
}

export function NetworkTab() {
  const kiosk = useKiosk()

  if (kiosk.lock?.enabled && !kiosk.lock.unlocked) {
    return <PinLockGate area="Devices & sync" />
  }

  return (
    <>
      <SyncSection />

      <ConnectSection />
    </>
  )
}
