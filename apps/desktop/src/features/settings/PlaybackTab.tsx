import type { AsyncState } from '../../app/state'
import type { AppStatus, Settings } from '../../services/types'
import { LangEditor, RangeField } from './controls'
import { BITRATE_LIMITS, CODECS, HDR_CHOICES, ON_OFF, RESOLUTIONS, TORRENT_PROFILES } from './choices'

export function PlaybackTab({ settings, update, status }: {
  settings: Settings
  update: (patch: Partial<Settings>) => Promise<void>
  status: AsyncState<AppStatus>
}) {
  return (
    <>
      <div className="card set-group">
        <h2>Playback</h2>
        <div className="set-row">
          <div>
            <div className="label">Preferred resolution</div>
            <div className="help">Sources closest to this rank first. Higher isn't automatically better: bigger files need more bandwidth.</div>
          </div>
          <div className="ctl">
            <div className="seg">
              {RESOLUTIONS.map((r) => (
                <button key={r.label} className={settings.preferredResolution === r.v ? 'active' : ''} aria-pressed={settings.preferredResolution === r.v} onClick={() => update({ preferredResolution: r.v })}>{r.label}</button>
              ))}
            </div>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Preferred codec</div>
            <div className="help">When sources offer a choice, this codec ranks higher. AV1 and HEVC are smaller for the same quality but need a newer GPU to decode smoothly.</div>
          </div>
          <div className="ctl">
            <div className="seg">
              {CODECS.map((c) => (
                <button key={c.label} className={settings.preferredCodec === c.v ? 'active' : ''} aria-pressed={settings.preferredCodec === c.v} onClick={() => update({ preferredCodec: c.v })}>{c.label}</button>
              ))}
            </div>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">HDR</div>
            <div className="help">{HDR_CHOICES.find((h) => h.v === settings.hdrPreference)?.help}</div>
          </div>
          <div className="ctl">
            <div className="seg">
              {HDR_CHOICES.map((h) => (
                <button key={h.v} className={settings.hdrPreference === h.v ? 'active' : ''} aria-pressed={settings.hdrPreference === h.v} onClick={() => update({ hdrPreference: h.v })}>{h.label}</button>
              ))}
            </div>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Highest bitrate (Mbit/s)</div>
            <div className="help">Sources that need more than this rank far down. It's estimated from file size and running time, so it applies when both are known.</div>
          </div>
          <div className="ctl">
            <div className="seg">
              {BITRATE_LIMITS.map((b) => (
                <button key={b.label} className={settings.maxBitrateMbps === b.v ? 'active' : ''} aria-pressed={settings.maxBitrateMbps === b.v} onClick={() => update({ maxBitrateMbps: b.v })}>{b.label}</button>
              ))}
            </div>
          </div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Audio languages</div>
            <div className="help">Two-letter codes, most preferred first. Used for ranking sources and picking the audio track.</div>
          </div>
          <div className="ctl"><LangEditor label="audio" value={settings.audioLanguages} onChange={(v) => update({ audioLanguages: v })} /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Subtitle languages</div>
            <div className="help">Subtitles in these languages turn on automatically. Leave empty to keep them off.</div>
          </div>
          <div className="ctl"><LangEditor label="subtitle" value={settings.subtitleLanguages} onChange={(v) => update({ subtitleLanguages: v })} /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Quick play</div>
            <div className="help">“Play” starts the best-ranked source straight away. Turn off to always choose from the list.</div>
          </div>
          <div className="ctl"><input className="switch" type="checkbox" checked={settings.quickPlay} onChange={(e) => update({ quickPlay: e.target.checked })} aria-label="Quick play" /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Autoplay next episode</div>
            <div className="help">Near the end of an episode, show “Up next” and continue with the same source after a short countdown.</div>
          </div>
          <div className="ctl"><input className="switch" type="checkbox" checked={settings.autoplayNext} onChange={(e) => update({ autoplayNext: e.target.checked })} aria-label="Autoplay next episode" /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Count as watched at</div>
            <div className="help">How much of a title has to play before it is marked watched and leaves Continue watching. The default is 92%. At 100% only the very end counts.</div>
          </div>
          <div className="ctl"><RangeField label="Watched threshold" value={settings.watchedPercent} min={70} max={100} step={1} format={(n) => (n === 100 ? 'Only at the end' : `${n}%`)} onCommit={(n) => update({ watchedPercent: n })} /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Switch source automatically</div>
            <div className="help">If a source won't start, fails, or keeps stalling, Nimbus moves to the next best one and carries on from the same spot. Turn off to stay on the source you picked.</div>
          </div>
          <div className="ctl"><input className="switch" type="checkbox" checked={settings.autoSwitchSource} onChange={(e) => update({ autoSwitchSource: e.target.checked })} aria-label="Switch source automatically" /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Hardware decoding</div>
            <div className="help">Uses your GPU to decode video. Turn off if you see green frames or artifacts.</div>
          </div>
          <div className="ctl"><input className="switch" type="checkbox" checked={settings.hardwareDecoding} onChange={(e) => update({ hardwareDecoding: e.target.checked })} aria-label="Hardware decoding" /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Discord Rich Presence</div>
            <div className="help">Show what you're watching on your Discord profile.</div>
          </div>
          <div className="ctl">
            <div className="seg" role="group" aria-label="Discord Rich Presence">
              {ON_OFF.map((o) => (
                <button key={o.label} className={settings.discordRichPresence === o.v ? 'active' : ''} aria-pressed={settings.discordRichPresence === o.v} onClick={() => update({ discordRichPresence: o.v })}>{o.label}</button>
              ))}
            </div>
          </div>
        </div>
      </div>

      <div className="card set-group">
        <h2>Torrents</h2>
        {status.data && !status.data.torrentAvailable ? (
          <div className="set-row">
            <div>
              <div className="label">Torrent streaming</div>
              <div className="help">This build doesn't include the torrent engine, so torrent sources are listed but can't be played.</div>
            </div>
          </div>
        ) : (
          <>
            <div className="set-row">
              <div>
                <div className="label">Play torrent sources</div>
                <div className="help">Streams torrents peer to peer. Other peers can see your IP address while one plays; use a VPN if that matters to you. Turn off to keep torrent sources unplayable.</div>
              </div>
              <div className="ctl"><input className="switch" type="checkbox" checked={settings.torrentEnabled} onChange={(e) => update({ torrentEnabled: e.target.checked })} aria-label="Play torrent sources" /></div>
            </div>
            {settings.torrentEnabled && (
              <div className="set-row">
                <div>
                  <div className="label">Torrent speed</div>
                  <div className="help">{TORRENT_PROFILES.find((p) => p.v === settings.torrentProfile)?.help}</div>
                </div>
                <div className="ctl">
                  <div className="seg">
                    {TORRENT_PROFILES.map((p) => (
                      <button key={p.v} className={settings.torrentProfile === p.v ? 'active' : ''} aria-pressed={settings.torrentProfile === p.v} onClick={() => update({ torrentProfile: p.v })}>{p.label}</button>
                    ))}
                  </div>
                </div>
              </div>
            )}
          </>
        )}
      </div>
    </>
  )
}
