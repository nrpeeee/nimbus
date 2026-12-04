import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './app/App'
import { inTauri } from './services/api'
import { initUiScale } from './services/uiScale'
import './styles/tailwind.css'

// The Linux webview (WebKitGTK) draws backdrop-filter blur slowly, so app.css swaps the frosted panels for solid ones
// there. Set before the first render so no frame is drawn with blur.
const ua = navigator.userAgent
// Inside the desktop app, WebKitGTK on tablet-chassis Linux devices (Steam Deck-style handhelds) can report "like Android".
const isLinuxDesktop = /Linux/.test(ua) && (inTauri || !/Android/.test(ua))
if (isLinuxDesktop) document.documentElement.dataset.platform = 'linux'
initUiScale()

const root = document.getElementById('root')
if (!root) throw new Error('Missing #root mount element')

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
