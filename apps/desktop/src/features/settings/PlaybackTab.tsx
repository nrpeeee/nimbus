import { useAsync } from '../../app/state'
import { api } from '../../services/api'
import type { Settings } from '../../services/types'
import { Switch } from '../../components/controls'
import { RangeField } from './controls'
import { Group, Row } from './rows'

export function RefreshRateMatchingRow({
  supported,
  checked,
  onChange,
}: {
  supported: boolean
  checked: boolean
  onChange: (v: boolean) => void
}) {
  if (!supported) return null
  return (
    <Row
      label="Match Display Frame Rate in Fullscreen"
      help="Automatically switches your display refresh rate (23.976 / 24 / 25 / 50 / 59.94 / 60 Hz) to match the video while playing in fullscreen, and restores your desktop refresh rate when exiting. Stays on this device."
    >
      <Switch checked={checked} onChange={onChange} label="Match display frame rate in fullscreen" />
    </Row>
  )
}

export function PlaybackTab({ settings, update }: {
  settings: Settings
  update: (patch: Partial<Settings>) => Promise<void>
}) {
  const videoChoices = useAsync(() => api.videoChoices().catch(() => null), [])
  return (
    <Group title="Playback">
      <Row label="Quick play" help="“Play” starts the best-ranked source straight away. Turn off to always choose from the list.">
        <Switch checked={settings.quickPlay} onChange={(v) => update({ quickPlay: v })} label="Quick play" />
      </Row>
      <Row label="Autoplay next episode" help="Near the end of an episode, show “Up next” and continue with the same source after a short countdown.">
        <Switch checked={settings.autoplayNext} onChange={(v) => update({ autoplayNext: v })} label="Autoplay next episode" />
      </Row>
      <Row label="Count as watched at" help="How much of a title has to play before it is marked watched and leaves Continue watching. The default is 92%. At 100% only the very end counts.">
        <RangeField label="Watched threshold" value={settings.watchedPercent} min={70} max={100} step={1} format={(n) => (n === 100 ? 'Only at the end' : `${n}%`)} onCommit={(n) => update({ watchedPercent: n })} />
      </Row>
      <Row label="Switch source automatically" help="If a source won't start, fails, or keeps stalling, Nimbus moves to the next best one and carries on from the same spot. Turn off to stay on the source you picked.">
        <Switch checked={settings.autoSwitchSource} onChange={(v) => update({ autoSwitchSource: v })} label="Switch source automatically" />
      </Row>
      <RefreshRateMatchingRow
        supported={videoChoices.data?.refreshRateMatchingSupported ?? false}
        checked={settings.matchFrameRate}
        onChange={(v) => update({ matchFrameRate: v })}
      />
    </Group>
  )
}
