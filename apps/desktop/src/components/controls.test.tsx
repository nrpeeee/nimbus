import { describe, expect, it, vi } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import {
  CustomSelect,
  computePopoverPosition,
  nextEnabledOptionIndex,
  type SelectOption,
} from './controls'

const OPTIONS: SelectOption[] = [
  { value: 'auto', label: 'Automatic' },
  { value: 'disabled-opt', label: 'Unavailable', disabled: true },
  { value: 'vulkan', label: 'Vulkan' },
  { value: 'opengl', label: 'OpenGL' },
]

describe('CustomSelect', () => {
  it('renders a dark combobox trigger without native <select> when closed', () => {
    const html = renderToStaticMarkup(
      <CustomSelect options={OPTIONS} value="vulkan" onChange={vi.fn()} aria-label="Graphics API" />,
    )
    expect(html).not.toContain('<select')
    expect(html).toContain('role="combobox"')
    expect(html).toContain('aria-haspopup="listbox"')
    expect(html).toContain('aria-expanded="false"')
    expect(html).toContain('aria-label="Graphics API"')
    expect(html).toContain('>Vulkan<')
    expect(html).not.toContain('role="listbox"')
  })

  it('renders accessible dark listbox options with aria-selected and disabled state when open', () => {
    const html = renderToStaticMarkup(
      <CustomSelect options={OPTIONS} value="vulkan" onChange={vi.fn()} aria-label="Graphics API" defaultOpen />,
    )
    expect(html).toContain('aria-expanded="true"')
    expect(html).toContain('role="listbox"')
    expect(html).toContain('nimbus-glass-elevated')
    expect(html).toContain('role="option"')
    expect(html).toContain('aria-selected="true"')
    expect(html).toContain('aria-disabled="true"')
    expect(html).toContain('>Automatic<')
    expect(html).toContain('>Unavailable<')
    expect(html).toContain('>Vulkan<')
    expect(html).toContain('>OpenGL<')
  })

  it('stays closed and sets disabled attribute when disabled', () => {
    const html = renderToStaticMarkup(
      <CustomSelect options={OPTIONS} value="auto" onChange={vi.fn()} disabled defaultOpen aria-label="Graphics API" />,
    )
    expect(html).toContain('disabled=""')
    expect(html).toContain('aria-expanded="false"')
    expect(html).not.toContain('role="listbox"')
  })

  it('positions popover downward with room below and flips upward near the bottom of the viewport', () => {
    const down = computePopoverPosition(
      { top: 100, bottom: 132, left: 40, right: 240, width: 200 },
      { width: 1280, height: 800 },
      6,
    )
    expect(down.placement).toBe('bottom')
    expect(down.top).toBe(136)
    expect(down.left).toBe(40)

    const up = computePopoverPosition(
      { top: 720, bottom: 752, left: 40, right: 240, width: 200 },
      { width: 1280, height: 800 },
      6,
    )
    expect(up.placement).toBe('top')
    expect(up.bottom).toBe(84)
  })

  it('right-aligns popover when the trigger sits near the right viewport edge', () => {
    const rightAligned = computePopoverPosition(
      { top: 80, bottom: 112, left: 1080, right: 1256, width: 176 },
      { width: 1280, height: 800 },
      5,
    )
    expect(rightAligned.right).toBe(24)
    expect(rightAligned.left).toBeUndefined()
  })

  it('skips disabled options during keyboard navigation and clamps at bounds', () => {
    expect(nextEnabledOptionIndex(OPTIONS, 0, 1)).toBe(2)
    expect(nextEnabledOptionIndex(OPTIONS, 2, 1)).toBe(3)
    expect(nextEnabledOptionIndex(OPTIONS, 3, 1)).toBe(3)
    expect(nextEnabledOptionIndex(OPTIONS, 2, -1)).toBe(0)
    expect(nextEnabledOptionIndex(OPTIONS, 0, -1)).toBe(0)
  })
})
