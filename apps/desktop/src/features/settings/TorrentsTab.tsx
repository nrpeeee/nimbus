import { useAsync } from '../../app/state'
import { api } from '../../services/api'
import type { Settings } from '../../services/types'
import { Switch } from '../../components/controls'
import { TORRENT_CACHE_BUDGETS, TORRENT_PROFILES } from './choices'
import { Choice, Group, Row } from './rows'
import { TorrentBindSection } from './TorrentBindSection'

export function TorrentsTab({ settings, update }: {
  settings: Settings
  update: (patch: Partial<Settings>) => Promise<void>
}) {
  const status = useAsync(() => api.status(), [])
  return (
    <Group title="Torrents" intro="These settings stay on this device. The cache budget applies to the next video you start.">
      {status.data && !status.data.torrentAvailable ? (
        <Row label="Torrent streaming" help="This build doesn't include the torrent engine, so torrent sources are listed but can't be played." />
      ) : (
        <>
          <Row label="Play torrent sources" help="Streams torrents peer to peer. Other peers can see your IP address while one plays; use a VPN if that matters to you. Turn off to keep torrent sources unplayable.">
            <Switch checked={settings.torrentEnabled} onChange={(v) => update({ torrentEnabled: v })} label="Play torrent sources" />
          </Row>
          {settings.torrentEnabled && (
            <>
              <Row label="Torrent speed" help={TORRENT_PROFILES.find((p) => p.v === settings.torrentProfile)?.help}>
                <Choice label="Torrent speed" value={settings.torrentProfile} options={TORRENT_PROFILES} onChange={(v) => update({ torrentProfile: v })} />
              </Row>
              <TorrentBindSection />
            </>
          )}
        </>
      )}
      <Row label="Max torrent cache budget" help={TORRENT_CACHE_BUDGETS.find((b) => b.v === (settings.torrentCacheBudgetMb ?? null))?.help ?? TORRENT_CACHE_BUDGETS[0]?.help}>
        <Choice label="Max torrent cache budget" value={settings.torrentCacheBudgetMb ?? null} options={TORRENT_CACHE_BUDGETS} onChange={(v) => update({ torrentCacheBudgetMb: v })} />
      </Row>
    </Group>
  )
}
