import { memo } from 'react'
import { useNavigate } from 'react-router-dom'
import { BatteryCharging, BatteryFull, BatteryLow, BatteryMedium, Cable, Wifi, WifiHigh, WifiLow, WifiOff } from 'lucide-react'
import { useKiosk } from '../app/kiosk'
import type { BatteryStatus, KioskSystemStatus, NetworkStatus } from '../services/types'

export function formatNetworkLabel(net?: NetworkStatus | null): string {
  if (!net || !net.connected) return 'Offline'
  if (net.kind === 'ethernet') return 'Wired'
  if (net.ssid) return net.signal != null ? `${net.ssid} · ${net.signal}%` : net.ssid
  return net.signal != null ? `Wi-Fi ${net.signal}%` : 'Wi-Fi'
}

export function formatNetworkShort(net?: NetworkStatus | null): string {
  if (!net || !net.connected) return 'Offline'
  if (net.kind === 'ethernet') return 'Wired'
  if (net.signal != null) return `${net.signal}%`
  return net.ssid || 'Wi-Fi'
}

export function formatBatteryLabel(bat: BatteryStatus): string {
  return bat.charging ? `Battery ${bat.percent}%, charging` : `Battery ${bat.percent}%`
}

export function batteryToneClass(bat: BatteryStatus): string {
  if (bat.charging) return 'text-ok'
  if (bat.percent <= 15) return 'text-danger'
  if (bat.percent <= 30) return 'text-warn'
  return 'text-pearl'
}

function WifiGlyph({ net }: { net?: NetworkStatus | null }) {
  if (!net || !net.connected) return <WifiOff className="h-3.5 w-3.5 text-warn" aria-hidden="true" />
  if (net.kind === 'ethernet') return <Cable className="h-3.5 w-3.5 text-ok" aria-hidden="true" />
  const sig = net.signal ?? 100
  if (sig <= 35) return <WifiLow className="h-3.5 w-3.5 text-warn" aria-hidden="true" />
  if (sig <= 70) return <WifiHigh className="h-3.5 w-3.5 text-pearl" aria-hidden="true" />
  return <Wifi className="h-3.5 w-3.5 text-ok" aria-hidden="true" />
}

function BatteryGlyph({ bat }: { bat: BatteryStatus }) {
  const tone = batteryToneClass(bat)
  if (bat.charging) return <BatteryCharging className={`h-4 w-4 ${tone}`} aria-hidden="true" />
  if (bat.percent <= 20) return <BatteryLow className={`h-4 w-4 ${tone}`} aria-hidden="true" />
  if (bat.percent <= 65) return <BatteryMedium className={`h-4 w-4 ${tone}`} aria-hidden="true" />
  return <BatteryFull className={`h-4 w-4 ${tone}`} aria-hidden="true" />
}

/**
 * Pure presentational status badge for Kiosk / Appliance Mode.
 * Displays Wi-Fi signal/connection state and (when present) battery percentage + charging state.
 */
export function KioskStatusBadgeView({
  status,
  onOpenSystem,
  className = '',
}: {
  status: KioskSystemStatus | null
  onOpenSystem?: () => void
  className?: string
}) {
  const net = status?.network ?? null
  const bat = status?.battery ?? null
  const netLabel = formatNetworkLabel(net)
  const netShort = formatNetworkShort(net)
  const ariaParts = [`System status: ${netLabel}`]
  if (bat) ariaParts.push(formatBatteryLabel(bat))
  ariaParts.push('Open System settings')

  return (
    <button
      type="button"
      onClick={onOpenSystem}
      aria-label={ariaParts.join('. ')}
      title={bat ? `${netLabel} · ${formatBatteryLabel(bat)}` : netLabel}
      className={`inline-flex h-7 cursor-pointer items-center gap-2.5 rounded-full border border-white/15 bg-panel px-3 text-xs font-medium text-pearl transition-colors hover:border-white/30 hover:bg-raised nimbus-focus ${className}`}
    >
      <span className="inline-flex items-center gap-1.5">
        <WifiGlyph net={net} />
        <span className="max-w-[8rem] truncate tabular-nums">{netShort}</span>
      </span>
      {bat && (
        <>
          <span aria-hidden="true" className="h-3 w-px bg-white/15" />
          <span className={`inline-flex items-center gap-1 tabular-nums ${batteryToneClass(bat)}`}>
            <BatteryGlyph bat={bat} />
            <span>{bat.percent}%</span>
          </span>
        </>
      )}
    </button>
  )
}

/** Top-corner Appliance Mode status badge; renders nothing outside Kiosk Mode. */
export const KioskStatusBadge = memo(function KioskStatusBadge({ className = '' }: { className?: string }) {
  const kiosk = useKiosk()
  const nav = useNavigate()
  if (!kiosk.enabled) return null
  return <KioskStatusBadgeView status={kiosk.status} onOpenSystem={() => nav('/settings?tab=system')} className={className} />
})
