import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './app/App'
import { StartupError } from './app/StartupError'
import { api, inTauri } from './services/api'
import { customFrame } from './components/WindowControls'
import { initUiScale } from './services/uiScale'
import './styles/index.css'

// The Linux webview (WebKitGTK) draws backdrop-filter blur slowly, so the stylesheets swap the frosted panels for solid
// ones there. Set before the first render so no frame is drawn with blur.
const ua = navigator.userAgent
// Inside the desktop app, WebKitGTK on tablet-chassis Linux devices (Steam Deck-style handhelds) can report "like Android".
const isLinuxDesktop = /Linux/.test(ua) && (inTauri || !/Android/.test(ua))
if (isLinuxDesktop) document.documentElement.dataset.platform = 'linux'
// On Windows the app draws its own title bar (the window has no system frame there; see tauri.windows.conf.json).
else if (customFrame) document.documentElement.dataset.platform = 'windows'
initUiScale()

const root = document.getElementById('root')
if (!root) throw new Error('Missing #root mount element')

// Asked first: if the database couldn't be opened there is no core, and nothing in the app would work.
void api
  .startupFailure()
  .catch(() => null)
  .then((failure) => createRoot(root).render(<StrictMode>{failure ? <StartupError failure={failure} /> : <App />}</StrictMode>))
