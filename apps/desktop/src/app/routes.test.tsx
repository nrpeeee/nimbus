import { describe, expect, it } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import { Link, MemoryRouter, Route, Routes, useParams, useSearchParams } from 'react-router-dom'
import { titleHref } from '../services/format'

function Title() {
  const { type, id } = useParams()
  const [params] = useSearchParams()
  return <p>{[type, id, params.get('provider')].join('|')}</p>
}

/** What Nimbus relies on the router for: a title's id can hold slashes and other special characters and must come back as it went in. */
describe('title addresses', () => {
  it.each(['tt0111161', 'custom:a/b?c#d', '100% ü &+'])('carry the id %s unchanged', (id) => {
    const provider = 'https://addon.example/x?y=1&z'
    const html = renderToStaticMarkup(
      <MemoryRouter initialEntries={[titleHref('series', id, provider)]}>
        <Routes>
          <Route path="/title/:type/:id" element={<Title />} />
          <Route path="*" element={<p>lost</p>} />
        </Routes>
      </MemoryRouter>,
    )
    expect(html).toBe(renderToStaticMarkup(<p>{['series', id, provider].join('|')}</p>))
  })

  it('are linked to as they were built', () => {
    const to = titleHref('movie', 'custom:a/b')
    expect(renderToStaticMarkup(<MemoryRouter><Link to={to}>x</Link></MemoryRouter>)).toContain(`href="${to}"`)
  })
})
