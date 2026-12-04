import type { Settings } from '../../services/types'
import { ColorPicker, RangeField, SubtitlePreview } from './controls'
import { SUBTITLE_FONTS } from './choices'
import { Select } from '../../components/Select'

export function SubtitlesTab({ settings, update }: { settings: Settings; update: (patch: Partial<Settings>) => Promise<void> }) {
  return (
    <>
      <div className="card set-group">
        <h2>Subtitles</h2>
        <div className="set-row">
          <div>
            <div className="label">Use subtitles from add-ons</div>
            <div className="help">Turn off to ignore every subtitle that add-ons offer (it also skips asking them, which makes the source list a little quicker). Subtitles inside the video file and ones you load yourself stay available.</div>
          </div>
          <div className="ctl"><input className="switch" type="checkbox" checked={settings.addonSubtitles} onChange={(e) => update({ addonSubtitles: e.target.checked })} aria-label="Use subtitles from add-ons" /></div>
        </div>
        <div className="set-row" style={{ alignItems: 'flex-start' }}>
          <div>
            <div className="label">Appearance</div>
            <div className="help">Applies to text subtitles, on this device, and to what's playing right now. Subtitles that carry their own styling (many .ass files) keep it.</div>
          </div>
          <div className="ctl"><SubtitlePreview s={settings} /></div>
        </div>
        <div className="set-row">
          <div className="label">Size</div>
          <div className="ctl"><RangeField label="Subtitle size" value={settings.subtitleSizePercent} min={50} max={200} step={5} format={(n) => `${n}%`} onCommit={(n) => update({ subtitleSizePercent: n })} /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Height</div>
            <div className="help">How far above the bottom edge they sit. Raise them if your screen crops the edges.</div>
          </div>
          <div className="ctl"><RangeField label="Subtitle height" value={100 - settings.subtitlePosition} min={0} max={40} format={(n) => (n === 0 ? 'Bottom' : `+${n}`)} onCommit={(n) => update({ subtitlePosition: 100 - n })} /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Font</div>
            <div className="help">If the font isn't installed on this device the player picks its own.</div>
          </div>
          <div className="ctl">
            <Select
              value={settings.subtitleFont}
              onChange={(v) => update({ subtitleFont: v })}
              ariaLabel="Subtitle font"
              options={[
                { value: '', label: 'Default' },
                ...(settings.subtitleFont && !SUBTITLE_FONTS.includes(settings.subtitleFont) ? [{ value: settings.subtitleFont, label: settings.subtitleFont }] : []),
                ...SUBTITLE_FONTS.map((f) => ({ value: f, label: f })),
              ]}
            />
          </div>
        </div>
        <div className="set-row">
          <div className="label">Color</div>
          <div className="ctl"><ColorPicker value={settings.subtitleColor} onCommit={(c) => update({ subtitleColor: c })} /></div>
        </div>
        <div className="set-row">
          <div className="label">Outline</div>
          <div className="ctl"><RangeField label="Subtitle outline" value={settings.subtitleOutline} min={0} max={10} format={(n) => (n === 0 ? 'None' : String(n))} onCommit={(n) => update({ subtitleOutline: n })} /></div>
        </div>
        <div className="set-row">
          <div className="label">Shadow</div>
          <div className="ctl"><RangeField label="Subtitle shadow" value={settings.subtitleShadow} min={0} max={10} format={(n) => (n === 0 ? 'None' : String(n))} onCommit={(n) => update({ subtitleShadow: n })} /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Background box</div>
            <div className="help">A dark box behind the text, for bright scenes.</div>
          </div>
          <div className="ctl"><input className="switch" type="checkbox" checked={settings.subtitleBackground} onChange={(e) => update({ subtitleBackground: e.target.checked })} aria-label="Subtitle background box" /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Remember delay for each language</div>
            <div className="help">When you nudge the subtitle delay, it's saved for that language and used the next time those subtitles show. Off by default: a delay that fixes one release is often wrong for the next.</div>
          </div>
          <div className="ctl"><input className="switch" type="checkbox" checked={settings.rememberSubtitleDelay} onChange={(e) => update({ rememberSubtitleDelay: e.target.checked })} aria-label="Remember subtitle delay for each language" /></div>
        </div>
        <div className="set-row">
          <div>
            <div className="label">Your own subtitle files</div>
            <div className="help">While something plays, open the audio and subtitles menu and choose “Add subtitle file…” (.srt, .ass, .ssa, .vtt or .sub). Text saved in other encodings is converted automatically.</div>
          </div>
        </div>
      </div>
    </>
  )
}
