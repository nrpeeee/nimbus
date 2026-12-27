import { describe, expect, it } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import { StartupError } from './StartupError'
import type { StartupFailure } from '../services/types'

const html = (problem: StartupFailure['problem']) =>
  renderToStaticMarkup(<StartupError failure={{ problem, message: 'file is not a database', dataDir: 'C:\\data' }} />)

describe('StartupError', () => {
  it('gives the reason and the data folder, and offers to start fresh without doing it', () => {
    const out = html('damagedDatabase')
    expect(out).toContain('file is not a database')
    expect(out).toContain('C:\\data')
    expect(out).toContain('Start fresh…')
    expect(out).not.toContain('Set aside and start fresh')
  })

  it('tells to update when the data is from a newer version', () => {
    expect(html('newerDatabase')).toContain('Install the latest version')
  })

  it('does not offer to replace a database that may be fine', () => {
    const out = html('other')
    expect(out).toContain('Try again')
    expect(out).not.toContain('Start fresh')
  })
})
