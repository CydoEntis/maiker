import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { Dialog as DialogPrimitive } from 'radix-ui'
import { Dialog, DialogPortal, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { APP_NAME } from '@/brand'
import { useInstalledAgents } from '@/features/workspace/model/newChatHost'
import { IntroMark, INTRO_MS, INTRO_STILL_MS } from './IntroMark'
import { MaikerMark } from '@/components/ui/maiker-mark'
import { AgentsStep } from './AgentsStep'
import { FolderStep } from './FolderStep'
import { LookStep, type Look } from './LookStep'
import { settingsFromSetup, STEPS, type SetupSettings, type Stage, type Step } from './setup'
import { useAgentInstalls } from './useAgentInstalls'
import { useProjectsFolder } from './useProjectsFolder'
import './onboarding.css'

type Props = {
  /** This computer's home folder, spelled out; empty until it is known. */
  home: string
  /** The saved start folder; empty means the home folder. */
  startFolder: string
  /** Opens the system's folder picker; the path picked, or null when cancelled. */
  onChooseFolder: (current: string) => Promise<string | null>
  /** Theme and font as they are now. */
  look: Look
  systemDark: boolean
  reducedMotion: boolean
  /** The themed window root the setup mounts in, so it reads the theme's tokens. */
  portalContainer: HTMLElement | null
  /** The last button, Skip or Esc: what to save, and the folder to open the first terminal in (null for a skip). */
  onFinish: (settings: SetupSettings & Partial<Look>, openIn: string | null) => void
}

const HEADING_ID = 'mx-onb-h'

const [FIRST_STEP] = STEPS

const HEADINGS: Record<Step, { title: string; lead: string }> = {
  agents: { title: `Welcome to ${APP_NAME}`, lead: `Open a terminal, type an agent’s name, and ${APP_NAME} tells you which ones need you.` },
  look: { title: 'Make it yours', lead: 'Swipe through themes. Every card is a live preview.' },
  folder: { title: 'Where’s your code?', lead: 'New terminals will start in this folder.' },
}

/**
 * The first run: the mark draws itself over the blurred app while the scans start, then one decision a screen. The last
 * button saves the choices and opens the first terminal; Skip or Esc saves them and opens none.
 */
export function Onboarding({ home, startFolder, onChooseFolder, look, systemDark, reducedMotion, portalContainer, onFinish }: Props) {
  const [stage, setStage] = useState<Stage>('intro')
  // Both scans and the installer are mounted with the drawing, so they run while it draws.
  const found = useInstalledAgents()
  const installs = useAgentInstalls()
  const folder = useProjectsFolder(home, startFolder.trim(), onChooseFolder)
  const heading = useRef<HTMLHeadingElement>(null)
  // Picked here and saved at the end, so the window does not change its colours under the pointer.
  const [picks, setPicks] = useState<Partial<Look>>({})
  const onLook = useCallback((patch: Partial<Look>) => { setPicks((current) => ({ ...current, ...patch })) }, [])

  useEffect(() => {
    if (stage !== 'intro') return undefined
    const timer = setTimeout(() => { setStage(FIRST_STEP) }, reducedMotion ? INTRO_STILL_MS : INTRO_MS)
    return () => { clearTimeout(timer) }
  }, [stage, reducedMotion])

  // The heading, not the first button, so Enter reads as "go on" and a screen reader starts at the top.
  useEffect(() => {
    if (stage !== 'intro') heading.current?.focus({ preventScroll: true })
  }, [stage])

  const finish = (open: boolean) => {
    const path = folder.path === '' ? home : folder.path
    onFinish({ ...picks, ...settingsFromSetup({ folder: path, home }) }, open ? path : null)
  }
  const skip = () => { finish(false) }

  const step = stage === 'intro' ? FIRST_STEP : stage
  const index = STEPS.indexOf(step)
  const back = STEPS[index - 1]
  const forward = () => {
    const next = STEPS[index + 1]
    if (next === undefined) finish(true)
    else setStage(next)
  }

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    // A menu of the window is drawn outside it, and its keys are its own.
    if (!event.currentTarget.contains(event.target as Node)) return
    if (stage === 'intro') {
      // Esc reaches `onEscapeKeyDown`, which does the same.
      if (event.key !== 'Escape') { event.preventDefault(); setStage(FIRST_STEP) }
      return
    }
    // On a button or a choice Enter belongs to that control.
    if (event.key !== 'Enter' || (event.target as HTMLElement).closest('button, input') !== null) return
    event.preventDefault()
    forward()
  }

  return (
    <Dialog open>
      <DialogPortal container={portalContainer}>
        <DialogPrimitive.Overlay data-slot="onboarding-veil" className="mx-onb-veil" />
        <DialogPrimitive.Content
          data-slot="dialog-content"
          className="mx-onb"
          data-reduce={reducedMotion}
          data-stage={stage}
          aria-describedby={undefined}
          onKeyDown={onKeyDown}
          onPointerDown={() => { if (stage === 'intro') setStage(FIRST_STEP) }}
          // Esc is the window's Skip, and a click outside does nothing: only Skip or the last button ends it.
          onEscapeKeyDown={(event) => { event.preventDefault(); if (stage === 'intro') setStage(FIRST_STEP); else skip() }}
          onInteractOutside={(event) => { event.preventDefault() }}
        >
          <DialogTitle className="mx-onb-sr">Set up {APP_NAME}</DialogTitle>
          {stage === 'intro' && <div className="mx-onb-sr" role="status">Opening {APP_NAME}. Press any key to skip.</div>}
          <IntroMark gone={stage !== 'intro'} />
          {stage !== 'intro' && (
            <section aria-labelledby={HEADING_ID} className="mx-onb-window">
              <button type="button" className="mx-onb-link mx-onb-skip" onClick={skip}>Skip</button>
              <div key={step} className="mx-onb-body">
                <header className="mx-onb-head">
                  {step === FIRST_STEP && <MaikerMark width={48} height={38} decorative />}
                  <h2 id={HEADING_ID} tabIndex={-1} ref={heading} className="mx-onb-title">{HEADINGS[step].title}</h2>
                  <p className="mx-onb-lead">{HEADINGS[step].lead}</p>
                </header>
                {step === 'agents' && <AgentsStep found={found} installs={installs} />}
                {step === 'look' && <LookStep look={{ ...look, ...picks }} systemDark={systemDark} portalContainer={portalContainer} onLook={onLook} />}
                {step === 'folder' && <FolderStep folder={folder} home={home} />}
              </div>
              <footer className="mx-onb-foot">
                <span>{back !== undefined && <Button variant="ghost" size="xl" onClick={() => { setStage(back) }}>Back</Button>}</span>
                <span className="mx-onb-dots" role="img" aria-label={`Step ${String(index + 1)} of ${String(STEPS.length)}`}>
                  {STEPS.map((name) => <i key={name} data-on={name === step} />)}
                </span>
                <Button variant="primary" size="xl" className="mx-onb-go" onClick={forward}>{index === STEPS.length - 1 ? 'Open my first terminal' : 'Continue'}</Button>
              </footer>
            </section>
          )}
        </DialogPrimitive.Content>
      </DialogPortal>
    </Dialog>
  )
}
