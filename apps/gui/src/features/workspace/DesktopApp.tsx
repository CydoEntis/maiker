import { useEffect, useState } from 'react'
import { rememberGround } from '@/data/bootGround'
import { APP_NAME } from '@/brand'
import { ReportDialog } from '@/features/problems/ReportDialog'
import { OutsideDocumentViewer } from '@/features/documents/OutsideDocumentViewer'
import { Toaster } from '@/components/ui/toaster'
import { KeyOverridesContext } from '@/features/shortcuts/platform'
import { Splash } from '@/features/welcome/Splash'
import { ReducedMotionContext } from './components/motion'
import { useCloseGuard } from './useCloseGuard'
import { useWorkspaceState } from './useWorkspaceState'
import { WorkspaceContext } from './workspaceContext'
import { WorkspaceSidebars } from './components/WorkspaceSidebars'
import { WorkspaceMain } from './components/WorkspaceMain'
import { WorkspaceDialogs } from './components/WorkspaceDialogs'
import { AppTitleBar } from './components/AppTitleBar'
import { WorkspaceSidePanel } from './components/WorkspaceSidePanel'
import { WindowServiceStatus } from './components/WindowServiceStatus'
import { ProjectIconContext } from './components/projectIconContext'
import { SessionCardsContext } from './components/sessionCardsContext'
import { StatusMarkStyleContext } from '@/components/ui/statusMarkStyle'
import './workspace.css'
import './components/sidebar.css'
import './components/pane.css'
import './components/menu.css'
import './components/dialogs.css'
import './components/session-dialogs.css'
import './components/frame.css'
import '@/features/agents/agents.css'

export function DesktopApp() {
  const workspace = useWorkspaceState()
  useCloseGuard()
  const { reducedMotion, setRoot, narrow, rootStyle, theme, preferences, machineSaid, sessionsQuery, welcomeOpen } = workspace
  // The next start opens on this theme's ground, not a flash of another colour.
  useEffect(() => { rememberGround(theme.roles.t0) }, [theme.roles.t0])
  // The first run draws the mark in its own welcome, so the splash is only for the starts after it.
  const [splash] = useState(() => !welcomeOpen)
  return (
    <WorkspaceContext.Provider value={workspace}>
    <ReducedMotionContext.Provider value={reducedMotion}>
    <KeyOverridesContext.Provider value={preferences.keyOverrides}>
    <StatusMarkStyleContext.Provider value={preferences.statusMarks}>
    <ProjectIconContext.Provider value={{ style: preferences.projectIconStyle, tint: preferences.projectIconTint }}>
    <SessionCardsContext.Provider value={preferences.sessionCards}>
        <div ref={setRoot} className={`mx-app${narrow ? ' is-narrow' : ''}`} style={rootStyle} data-motion={reducedMotion ? 'reduced' : 'full'} data-theme-kind={theme.light ? 'light' : 'dark'} data-side={preferences.sidebarSide}>
          <AppTitleBar />
          <div className="mx-window" role="application" aria-label={APP_NAME}>
              <WorkspaceSidebars />
              <WorkspaceMain />
              <WorkspaceSidePanel />
            <WorkspaceDialogs />
            <WindowServiceStatus />
          </div>
          <OutsideDocumentViewer
            wrap={{ on: preferences.wrapLines, toggle: () => { workspace.setPreferences((current) => ({ ...current, wrapLines: !current.wrapLines })) } }}
            onCopyPath={(path) => { workspace.copyText(path, 'Path') }}
          />
          <Toaster />
          <ReportDialog />
          {splash && <Splash ready={!sessionsQuery.isPending} reducedMotion={reducedMotion} />}
          <div className="sr-only" role="status" aria-live="polite" aria-atomic="true">{machineSaid}</div>
        </div>
    </SessionCardsContext.Provider>
    </ProjectIconContext.Provider>
    </StatusMarkStyleContext.Provider>
    </KeyOverridesContext.Provider>
    </ReducedMotionContext.Provider>
    </WorkspaceContext.Provider>
  )
}
