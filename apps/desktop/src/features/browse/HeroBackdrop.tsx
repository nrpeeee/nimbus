import { useEffect, useRef, useState } from 'react'
import { useSelection } from '../../app/selection'
import { useDetails } from '../../services/detailsCache'
import { artUrl, useArtwork } from '../../services/artwork'
import { useAmbient } from '../../services/ambient'

const MASK = 'linear-gradient(to bottom, rgba(0,0,0,1) 0%, rgba(0,0,0,1) 40%, rgba(0,0,0,0.7) 62%, rgba(0,0,0,0.3) 82%, rgba(0,0,0,0) 100%)'

/**
 * The full-bleed artwork behind the top of the page: the featured title's backdrop, spanning the whole canvas. A
 * multi-stop vignette (left edge, corners, and a long fade at the bottom) melts it into the page background, and
 * it scrolls away with the page. It crossfades when the stage moves to the next title.
 */
export function HeroBackdrop() {
  const { hero } = useSelection()
  const details = useDetails(hero)
  const bg = hero && details.settled ? (details.data?.details.background ?? hero.poster ?? null) : null
  const art = useArtwork(bg, true)

  // Keep the last loaded image until the next one is ready, so changing the title crossfades instead of flashing.
  const [shown, setShown] = useState<{ src: string; tint: string | null } | null>(null)
  useEffect(() => {
    if (bg && art.ready) setShown({ src: bg, tint: art.tint })
  }, [bg, art.ready, art.tint])
  useAmbient(shown?.tint)

  const box = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const el = document.getElementById('content')
    if (!el) return
    const h = () => {
      if (box.current) box.current.style.transform = `translate3d(0, ${-el.scrollTop}px, 0)`
    }
    h()
    el.addEventListener('scroll', h, { passive: true })
    return () => el.removeEventListener('scroll', h)
  }, [])

  if (!shown) return null
  return (
    <div ref={box} aria-hidden="true" className="pointer-events-none absolute inset-x-0 top-0 z-0 h-[640px] overflow-hidden will-change-transform sm:h-[700px]">
      <div className="absolute inset-0" style={{ WebkitMaskImage: MASK, maskImage: MASK }}>
        <div
          key={shown.src}
          className="h-full w-full scale-[1.03] transform-gpu animate-[stage-in_900ms_ease-out_both] bg-cover bg-[position:70%_20%]"
          style={{ backgroundImage: `url("${artUrl(shown.src)}")` }}
        />
      </div>
      <div
        className="absolute inset-0"
        style={{
          background: [
            // left edge: the title's side is darker so the type always reads
            'linear-gradient(90deg, rgba(9,10,15,0.86) 0%, rgba(9,10,15,0.62) 24%, rgba(9,10,15,0.22) 52%, rgba(9,10,15,0.08) 72%, rgba(9,10,15,0.3) 100%)',
            // corners and edges
            'radial-gradient(130% 95% at 62% 22%, transparent 42%, rgba(9,10,15,0.5) 78%, rgba(9,10,15,0.85) 100%)',
            // the canvas rising from the bottom
            'linear-gradient(180deg, rgba(9,10,15,0.5) 0%, rgba(9,10,15,0.1) 18%, rgba(9,10,15,0.18) 46%, color-mix(in srgb, var(--bg) 70%, transparent) 70%, color-mix(in srgb, var(--bg) 94%, transparent) 88%, var(--bg) 100%)',
            shown.tint ? `radial-gradient(ellipse 60% 50% at 70% 28%, color-mix(in srgb, ${shown.tint} 16%, transparent) 0%, transparent 72%)` : '',
          ].filter(Boolean).join(', '),
        }}
      />
    </div>
  )
}
