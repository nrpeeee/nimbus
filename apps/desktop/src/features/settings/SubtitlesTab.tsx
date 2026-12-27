import type { Settings } from '../../services/types'
import { Switch } from '../../components/controls'
import { ColorPicker, LangEditor, RangeField, SubtitlePreview } from './controls'
import { Group, Row, Select } from './rows'
import { SUBTITLE_FONTS } from './choices'

export function SubtitlesTab({ settings, update }: { settings: Settings; update: (patch: Partial<Settings>) => Promise<void> }) {
  return (
    <>
      <Group title="Languages">
          <Row top label="Subtitle languages" help="Subtitles in these languages turn on automatically. Leave empty to keep them off.">
            <LangEditor label="subtitle" value={settings.subtitleLanguages} onChange={(v) => update({ subtitleLanguages: v })} />
          </Row>
      </Group>
      <Group title="Subtitles">
        <Row label="Use subtitles from extensions" help="Turn off to ignore every subtitle that extensions offer (it also skips asking them, which makes the source list a little quicker). Subtitles inside the video file and ones you load yourself stay available.">
          <Switch checked={settings.addonSubtitles} onChange={(v) => update({ addonSubtitles: v })} label="Use subtitles from extensions" />
        </Row>
        <Row top label="Appearance" help="Applies to text subtitles, on this device, and to what's playing right now. Subtitles that carry their own styling (many .ass files) keep it.">
          <SubtitlePreview s={settings} />
        </Row>
        <Row label="Size">
          <RangeField label="Subtitle size" value={settings.subtitleSizePercent} min={50} max={200} step={5} format={(n) => `${n}%`} onCommit={(n) => update({ subtitleSizePercent: n })} />
        </Row>
        <Row label="Height" help="How far above the bottom edge they sit. Raise them if your screen crops the edges.">
          <RangeField label="Subtitle height" value={100 - settings.subtitlePosition} min={0} max={40} format={(n) => (n === 0 ? 'Bottom' : `+${n}`)} onCommit={(n) => update({ subtitlePosition: 100 - n })} />
        </Row>
        <Row label="Font" help="If the font isn't installed on this device the player picks its own.">
          <Select value={settings.subtitleFont} onChange={(e) => update({ subtitleFont: e.target.value })} aria-label="Subtitle font">
            <option value="">Default</option>
            {settings.subtitleFont && !SUBTITLE_FONTS.includes(settings.subtitleFont) && <option value={settings.subtitleFont}>{settings.subtitleFont}</option>}
            {SUBTITLE_FONTS.map((f) => <option key={f} value={f}>{f}</option>)}
          </Select>
        </Row>
        <Row label="Color">
          <ColorPicker value={settings.subtitleColor} onCommit={(c) => update({ subtitleColor: c })} />
        </Row>
        <Row label="Outline">
          <RangeField label="Subtitle outline" value={settings.subtitleOutline} min={0} max={10} format={(n) => (n === 0 ? 'None' : String(n))} onCommit={(n) => update({ subtitleOutline: n })} />
        </Row>
        <Row label="Shadow">
          <RangeField label="Subtitle shadow" value={settings.subtitleShadow} min={0} max={10} format={(n) => (n === 0 ? 'None' : String(n))} onCommit={(n) => update({ subtitleShadow: n })} />
        </Row>
        <Row label="Background box" help="A dark box behind the text, for bright scenes.">
          <Switch checked={settings.subtitleBackground} onChange={(v) => update({ subtitleBackground: v })} label="Subtitle background box" />
        </Row>
        <Row label="Remember delay for each language" help="When you nudge the subtitle delay, it's saved for that language and used the next time those subtitles show. Off by default: a delay that fixes one release is often wrong for the next.">
          <Switch checked={settings.rememberSubtitleDelay} onChange={(v) => update({ rememberSubtitleDelay: v })} label="Remember subtitle delay for each language" />
        </Row>
        <Row label="Your own subtitle files" help="While something plays, open the audio and subtitles menu and choose “Add subtitle file…” (.srt, .ass, .ssa, .vtt or .sub). Text saved in other encodings is converted automatically." />
      </Group>
    </>
  )
}
