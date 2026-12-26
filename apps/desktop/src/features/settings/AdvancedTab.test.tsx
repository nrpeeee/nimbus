import { describe, expect, it, vi } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import { RefreshRateMatchingRow } from './AdvancedTab'

describe('RefreshRateMatchingRow', () => {
  it('renders the refresh-rate matching toggle when supported (Windows)', () => {
    const html = renderToStaticMarkup(
      <RefreshRateMatchingRow supported={true} checked={true} onChange={vi.fn()} />,
    )
    expect(html).toContain('Match Display Frame Rate in Fullscreen')
    expect(html).toContain('aria-label="Match display frame rate in fullscreen"')
    expect(html).toContain('checked=""')
  })

  it('hides the refresh-rate matching toggle on unsupported platforms (Linux/macOS)', () => {
    const html = renderToStaticMarkup(
      <RefreshRateMatchingRow supported={false} checked={false} onChange={vi.fn()} />,
    )
    expect(html).toBe('')
  })
})
