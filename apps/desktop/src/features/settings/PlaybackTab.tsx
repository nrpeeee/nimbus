import { useAsync } from '../../app/state'
import { api } from '../../services/api'
import type { Settings } from '../../services/types'
import { Switch } from '../../components/controls'
import { LangEditor, RangeField } from './controls'
import { Choice, Group, Row } from './rows'
import { AUDIO_FORMATS, BITRATE_LIMITS, CODECS, HDR_CHOICES, ON_OFF, RESOLUTIONS, TORRENT_PROFILES } from './choices'
import { TorrentBindSection } from './TorrentBindSection'

export function PlaybackTab({ settings, update }: {
  settings: Settings
  update: (patch: Partial<Settings>) => Promise<void>
}) {
  const status = useAsync(() => api.status(), [])
  return (
    <>
      <Group title="Playback">
        <Row label="Preferred resolution" help="Sources closest to this rank first. Higher isn't automatically better: bigger files need more bandwidth.">
          <Choice label="Preferred resolution" value={settings.preferredResolution} options={RESOLUTIONS} onChange={(v) => update({ preferredResolution: v })} />
        </Row>
        <Row label="Preferred codec" help="When sources offer a choice, this codec ranks higher. AV1 and HEVC are smaller for the same quality but need a newer GPU to decode smoothly.">
          <Choice label="Preferred codec" value={settings.preferredCodec} options={CODECS} onChange={(v) => update({ preferredCodec: v })} />
        </Row>
        <Row label="HDR" help={HDR_CHOICES.find((h) => h.v === settings.hdrPreference)?.help}>
          <Choice label="HDR" value={settings.hdrPreference} options={HDR_CHOICES} onChange={(v) => update({ hdrPreference: v })} />
        </Row>
        <Row label="Audio format" help={AUDIO_FORMATS.find((a) => a.v === settings.audioFormat)?.help}>
          <Choice label="Audio format" value={settings.audioFormat} options={AUDIO_FORMATS} onChange={(v) => update({ audioFormat: v })} />
        </Row>
        <Row label="Highest bitrate (Mbit/s)" help="Sources that need more than this rank far down. It's estimated from file size and running time, so it applies when both are known.">
          <Choice label="Highest bitrate" value={settings.maxBitrateMbps} options={BITRATE_LIMITS} onChange={(v) => update({ maxBitrateMbps: v })} />
        </Row>
        <Row top label="Audio languages" help="Two-letter codes, most preferred first. Used for ranking sources and picking the audio track.">
          <LangEditor label="audio" value={settings.audioLanguages} onChange={(v) => update({ audioLanguages: v })} />
        </Row>
        <Row top label="Subtitle languages" help="Subtitles in these languages turn on automatically. Leave empty to keep them off.">
          <LangEditor label="subtitle" value={settings.subtitleLanguages} onChange={(v) => update({ subtitleLanguages: v })} />
        </Row>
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
        <Row label="Hardware decoding" help="Uses your GPU to decode video. Turn off if you see green frames or artifacts.">
          <Switch checked={settings.hardwareDecoding} onChange={(v) => update({ hardwareDecoding: v })} label="Hardware decoding" />
        </Row>
        <Row label="Discord Rich Presence" help="Show what you're watching on your Discord profile.">
          <Choice label="Discord Rich Presence" value={settings.discordRichPresence} options={ON_OFF} onChange={(v) => update({ discordRichPresence: v })} />
        </Row>
      </Group>

      <Group title="Torrents">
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
      </Group>
    </>
  )
}
