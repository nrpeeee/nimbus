import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './app/App'
import { initUiScale } from './services/uiScale'
import './styles/app.css'

// The Linux webview (WebKitGTK) draws backdrop-filter blur slowly, so app.css swaps the frosted panels for solid ones
// there. Set before the first render so no frame is drawn with blur.
const ua = navigator.userAgent
if (/Linux/.test(ua) && !/Android/.test(ua)) document.documentElement.dataset.platform = 'linux'
initUiScale()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
