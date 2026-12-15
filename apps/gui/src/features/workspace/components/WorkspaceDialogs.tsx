import { MoveToMachineDialog } from './MoveToMachineDialog'
import { LOCAL_MACHINE } from '@/api/machines'
import { addWorktree } from '@/api/daemon'
import { listenMachineUpdateProgress, listSshHosts, machineActivity } from '@/api/machines'
import { DesktopSettings, type MachinesInfo } from '@/features/settings/components/DesktopSettings'
import { CommandPalette } from './CommandPalette'
import { HoverTips } from './HoverTips'
import { ShortcutOverlay } from '@/features/shortcuts/ShortcutOverlay'
import { Onboarding } from '@/features/welcome/Onboarding'
import { markWelcomed } from '@/features/welcome/welcomed'
import { offerCoachMark } from '@/features/welcome/coachMarkState'
import { UpdatedNotice } from '@/features/updates/UpdatedNotice'
import { UpdateWindow } from '@/features/updates/UpdateWindow'
import { skipUpdate } from '@/features/updates/updateMemory'
import { updaterSummary } from '@/features/updates/useUpdater'
import { ServiceBehindNotice } from '@/features/updates/ServiceBehindNotice'
import { useServiceFinishing } from '@/features/updates/serviceUpdateStatus'
import { abilitiesOf } from '../model/agentAbilities'
import { moveRefusal } from '../model/moveToWorktree'
import { NewWorktreeDialog } from '@/features/worktrees/NewWorktreeDialog'
import { SpecialistsDialog } from './SpecialistsDialog'
import { MachineUpdateDialog } from './MachineUpdateDialog'
import { ConfirmHost } from '@/features/confirm/ConfirmDialog'
import { DraftGuardHost } from '@/features/documents/DraftGuardHost'
import { RenameDialog, RenameMachineDialog } from './RenameDialog'
import { StatusHistoryDialog } from './StatusHistoryDialog'
import { AwayDialog } from './AwayDialog'
import { FanOutCompare } from './FanOutCompare'
import { FanOutDialog } from './FanOutDialog'
import { ReviewQueueDialog } from './ReviewQueueDialog'
import { ImportSessions } from './ImportSessions'
import { RecentSessionsDialog } from './RecentSessionsDialog'
import { ResumeDialog } from './ResumeDialog'
import { resolveStartFolder } from '../model/startFolder'
import { withNickname, writeMachineNicknames } from '@/data/machineNicknames'
import { workingFolders, type SessionView } from '../model/session'
import { sessionTask } from '../model/worktreeName'
import { Keycaps } from '@/features/shortcuts/Keycaps'
import { OpenProjectPalette } from '@/features/open-project/OpenProjectPalette'
import { ADD_MACHINE } from '../useOpenProject'
import { osOfPlatform, paletteMachinesOf } from '@/features/open-project/paletteMachines'
import { projectOfFolder } from '../projectOfFolder'
import { OpenWorktreeDialog } from './OpenWorktreeDialog'
import { useOpenWorktreeDialog } from '../useProjectActions'
import { useWorkspace } from '../workspaceContext'
import { KeptWorktreesDialog } from '@/features/worktrees/KeptWorktreesDialog'
import { HelpersRequestDialog, SecretDialog } from './OutsideAskDialogs'
import { sendHelpersAnswer } from '../useOutsideAsks'
import { projectOf as projectNameOf, rowTitle } from '../model/sidebar'

/** What opens over or beside the panes: Inspect, the palette, Settings and each dialog. */
export function WorkspaceDialogs() {
  const { worktreeIn, setWorktreeIn, newTerminal, updateOffer, serviceNotice, updateWindowOpen, setUpdateWindowOpen, stopOpeningUpdateWindow, setSkippedVersion, signInGitHub, gitHubSignInsEnded, signInAgent, sessionsQuery, mismatch, focusMode, projectOf, shortcutsOpen, platform, root, setShortcutsOpen, welcomeOpen, preferences, setPreferences, setWelcomeOpen, paletteOpen, paletteItems, paletteOutputItem, setPaletteOpen, focusedId, sessionMap, needsElsewhere, setFocusMode, focusModeChord, worktreeFrom, createWorktree, moveToWorktree, setWorktreeFrom, projectWorktreeFrom, setProjectWorktreeFrom, heads, sessions, updateAsk, setUpdateAsk, updateNamed, pendingConfirm, renamingMachine, machineNicknames, setMachineNicknames, setRenamingMachine, renameId, saveName, setRenameId, historyId, setHistoryId, away, reviewFan, moveToMachine, showSessionById, settingsSection, setSettingsSection, systemReducedMotion, systemDark, previewThemeSoon, showTestNotice, updater, restartNow, setPreviewTheme, online, runningVersion, machinesKnown, retryNamed, removeNamed, grantNamed, copyCommand, addNamed, openLoginNamed, cancelAdding, reducedMotion, usageInfo, chooseStartFolder, updatedTo, setUpdatedTo, restarting, home, recentOpen, setRecentOpen, reopenSession, keptWorktreesOpen, setKeptWorktreesOpen, importOpen, setImportOpen, importSessions, startNewChat, specialistsId, setSpecialistsId, starting, afterAppUpdate, openProject, setOpenProject, openedProjects, sidebarMachineHeads, openAsk, setOpenAsk, paneSessions, cutOff, cutOffOpen, resumeAfterRestart, closeAllCutOff } = useWorkspace()
  // The session whose request is open, while it still asks: an answer from anywhere closes the dialog with it.
  const asker = openAsk === null ? undefined : paneSessions.get(openAsk.sessionId)
  const askedSecret = openAsk?.kind === 'secret' ? asker?.secretAsk.find((ask) => ask.id === openAsk.askId) : undefined
  const serviceFinishing = useServiceFinishing()
  const openWorktree = useOpenWorktreeDialog()
  // However the first run ends it is not shown again, and the side-panel tip is offered once.
  const endWelcome = () => { markWelcomed(); setWelcomeOpen(false); offerCoachMark() }
  // One set of host calls for Settings › Remote machines and the palette's New machine level.
  const machinesInfo: MachinesInfo = { known: machinesKnown, list: heads.filter((head) => head.name !== null), onRetry: retryNamed, onRemove: removeNamed, onGrant: grantNamed, onUpdate: updateNamed, onAskUpdate: (name, action) => { setUpdateAsk({ name, action }) }, onCheckActivity: machineActivity, onCopyCommand: copyCommand, onOpenLogin: (machine) => { const name = heads.find((head) => head.machine === machine)?.name; if (name) openLoginNamed(machine, name) }, onRename: (name, nickname) => { const next = withNickname(machineNicknames, name, nickname); setMachineNicknames(next); writeMachineNicknames(next) }, sessionsOn: (machine) => sessions.filter((session) => session.machine === machine).length, add: { loadHosts: listSshHosts, onAdd: addNamed, onCancel: cancelAdding, onProgress: listenMachineUpdateProgress, open: () => { setOpenProject(ADD_MACHINE) } } }
  return (
    <>
      {/* A service on another protocol has its own card; this is for one that still talks but runs an older release. */}
      {mismatch === null && <ServiceBehindNotice sessionsQuery={sessionsQuery} restartServiceWhenIdle={preferences.restartServiceWhenIdle} starting={starting} afterAppUpdate={afterAppUpdate} />}
            <HoverTips />
            {shortcutsOpen && <ShortcutOverlay platform={platform} portalContainer={root} onClose={() => { setShortcutsOpen(false) }} />}
            {welcomeOpen && (
              <Onboarding
                reducedMotion={reducedMotion}
                portalContainer={root}
                home={home}
                startFolder={preferences.startFolder}
                onChooseFolder={chooseStartFolder}
                look={preferences}
                systemDark={systemDark}
                onFinish={(settings, openIn) => {
                  setPreferences((current) => ({ ...current, ...settings }))
                  endWelcome()
                  // The folder is passed along: the setting just saved is not read back yet.
                  if (openIn !== null) newTerminal(LOCAL_MACHINE, openIn || undefined)
                }}
              />
            )}
            {paletteOpen && <CommandPalette items={paletteItems} outputItem={paletteOutputItem} onClose={() => { setPaletteOpen(false) }} />}
            {focusMode && (
              <div className="mx-focus-pill" role="status">
                <span className="mx-focus-tag">Focus</span>
                {focusedId && sessionMap.get(focusedId) && <span>{projectOf.get(focusedId)?.name} · {sessionMap.get(focusedId)?.cwdLabel} · {sessionMap.get(focusedId)?.process}</span>}
                <span className={needsElsewhere > 0 ? 'mx-focus-needs' : undefined}>{needsElsewhere > 0 ? `${String(needsElsewhere)} need you elsewhere` : 'Nothing else needs you'}</span>
                <button type="button" className="mx-focus-exit" onClick={() => { setFocusMode(false) }}>Exit <Keycaps chord={focusModeChord} /></button>
              </div>
            )}
            {worktreeFrom && (
              <NewWorktreeDialog
                term={worktreeFrom.pane}
                repoName={worktreeFrom.repoName ?? worktreeFrom.cwdLabel}
                machine={worktreeFrom.machine}
                folder={worktreeFrom.repoRoot ?? worktreeFrom.cwd}
                task={sessionTask(worktreeFrom)}
                {...(worktreeFrom.branch === null ? {} : { fromBranch: worktreeFrom.branch })}
                {...(abilitiesOf(worktreeFrom.process).moveToWorktree ? { move: { blocked: moveRefusal(worktreeFrom), run: async (branch: string) => { setWorktreeFrom(null); await moveToWorktree(worktreeFrom, branch) } } } : {})}
                onCreate={(branch, base) => createWorktree(worktreeFrom, branch, base)}
                onCancel={() => { setWorktreeFrom(null) }}
              />
            )}
            {openWorktree && <OpenWorktreeDialog {...openWorktree} />}
            {/* From a project heading: the session only lends its repository, so no name from its task and no move of its chat. */}
            {worktreeIn !== null && (
              <NewWorktreeDialog
                repoName={worktreeIn.name}
                machine={worktreeIn.machine}
                folder={worktreeIn.folder}
                onCreate={async (branch, base) => {
                  const folder = await addWorktree(worktreeIn.folder, branch, worktreeIn.machine, base ?? undefined)
                  setWorktreeIn(null)
                  newTerminal(worktreeIn.machine, folder)
                }}
                onCancel={() => { setWorktreeIn(null) }}
              />
            )}
            {projectWorktreeFrom && (
              <NewWorktreeDialog
                term={projectWorktreeFrom.pane}
                repoName={projectWorktreeFrom.repoName ?? projectWorktreeFrom.cwdLabel}
                machine={projectWorktreeFrom.machine}
                folder={projectWorktreeFrom.repoRoot ?? projectWorktreeFrom.cwd}
                {...(projectWorktreeFrom.branch === null ? {} : { fromBranch: projectWorktreeFrom.branch })}
                onCreate={async (branch, base) => { await createWorktree(projectWorktreeFrom, branch, base); setProjectWorktreeFrom(null) }}
                onCancel={() => { setProjectWorktreeFrom(null) }}
              />
            )}
            {specialistsId !== null && sessionMap.get(specialistsId) !== undefined && (
              <SpecialistsDialog
                title={(sessionMap.get(specialistsId) as SessionView).cwdLabel}
                term={(sessionMap.get(specialistsId) as SessionView).pane}
                onClose={() => { setSpecialistsId(null) }}
              />
            )}
            {updateAsk !== null && (
              <MachineUpdateDialog
                name={updateAsk.name}
                action={updateAsk.action}
                checkActivity={machineActivity}
                onUpdate={(whenIdle) => { setUpdateAsk(null); void updateNamed(updateAsk.name, updateAsk.action, whenIdle) }}
                onCancel={() => { setUpdateAsk(null) }}
              />
            )}
            {asker !== undefined && openAsk?.kind === 'helpers' && asker.helperAsk.length > 0 && (
              <HelpersRequestDialog
                asker={{ name: rowTitle(asker), project: projectNameOf(asker) }}
                tasks={asker.helperAsk}
                online={online}
                onAnswer={(choice) => { setOpenAsk(null); sendHelpersAnswer(asker, choice) }}
                onCancel={() => { setOpenAsk(null) }}
              />
            )}
            {asker !== undefined && askedSecret !== undefined && (
              <SecretDialog key={askedSecret.id} asker={{ name: rowTitle(asker), project: projectNameOf(asker) }} ask={askedSecret} machine={asker.machine} online={online} onDone={() => { setOpenAsk(null) }} />
            )}
            <ConfirmHost pending={pendingConfirm} />
            <DraftGuardHost />
            {renamingMachine !== null && (
              <RenameMachineDialog
                machine={renamingMachine}
                nickname={machineNicknames[renamingMachine.toLowerCase()] ?? ''}
                onSave={(nickname) => {
                  const next = withNickname(machineNicknames, renamingMachine, nickname)
                  setMachineNicknames(next)
                  writeMachineNicknames(next)
                  setRenamingMachine(null)
                }}
                onCancel={() => { setRenamingMachine(null) }}
              />
            )}
            {cutOffOpen && !preferences.autoResume && <ResumeDialog sessions={cutOff} home={home} machines={sidebarMachineHeads} onResume={resumeAfterRestart} onCloseAll={closeAllCutOff} onReconnect={retryNamed} />}
            {keptWorktreesOpen && (
              <KeptWorktreesDialog
                machines={paletteMachinesOf(sidebarMachineHeads, home)}
                busyFolders={(machine) => workingFolders(sessions, machine)}
                onClose={() => { setKeptWorktreesOpen(false) }}
              />
            )}
            {importOpen && <ImportSessions home={home} locked={starting} onImport={importSessions} onCancel={() => { setImportOpen(false) }} />}
            {recentOpen && <RecentSessionsDialog home={home} onPick={reopenSession} onStart={startNewChat} onReopened={() => { setRecentOpen(false) }} onCancel={() => { setRecentOpen(false) }} />}
            {renameId !== null && sessionMap.get(renameId) && (
              <RenameDialog session={sessionMap.get(renameId) as SessionView} onSave={(name) => { saveName(renameId, name) }} onCancel={() => { setRenameId(null) }} />
            )}
            {reviewFan.reviewOpen && (
              <ReviewQueueDialog items={reviewFan.reviewItems} sessions={sessionMap} onRead={reviewFan.readTurn} onApprove={reviewFan.approve} onMerge={reviewFan.merge} onFeedback={reviewFan.feedback} onClose={() => { reviewFan.setReviewOpen(false) }} />
            )}
            {reviewFan.fanOutAt !== null && (
              <FanOutDialog folder={reviewFan.fanOutAt.folder} project={reviewFan.fanOutAt.project} onStart={(prompt, agents) => { if (reviewFan.fanOutAt !== null) reviewFan.startFanOut(reviewFan.fanOutAt, prompt, agents) }} onClose={() => { reviewFan.setFanOutAt(null) }} />
            )}
            {reviewFan.comparing !== null && (
              <FanOutCompare fan={reviewFan.comparing} sessions={sessions} onKeep={(id) => { if (reviewFan.comparing !== null) reviewFan.keep(reviewFan.comparing, id) }} onRead={reviewFan.readChanges} onClose={() => { reviewFan.setComparing(null) }} />
            )}
            {away.shown !== null && (
              <AwayDialog rows={away.shown.rows} gone={away.shown.gone} sessions={sessionMap} onJump={showSessionById} onClose={away.close} />
            )}
            {moveToMachine.movingId !== null && sessionMap.has(moveToMachine.movingId) && (
              <MoveToMachineDialog
                session={sessionMap.get(moveToMachine.movingId) as SessionView}
                targets={moveToMachine.targets}
                onMove={(target) => moveToMachine.move(sessionMap.get(moveToMachine.movingId ?? '') as SessionView, target)}
                onClose={() => { moveToMachine.setMovingId(null) }}
              />
            )}
            {historyId !== null && sessionMap.has(historyId) && (
              <StatusHistoryDialog session={sessionMap.get(historyId) as SessionView} onClose={() => { setHistoryId(null) }} />
            )}
            {openProject !== null && (
              <OpenProjectPalette
                mode="open"
                start={openProject.start}
                machines={paletteMachinesOf(sidebarMachineHeads, resolveStartFolder(preferences.startFolder, home))}
                localOs={osOfPlatform(platform)}
                home={home}
                opened={openedProjects.opened}
                onTake={async ({ machine, folder }) => {
                  if (openProject.purpose === 'session') {
                    newTerminal(machine, folder)
                    return
                  }
                  const head = sidebarMachineHeads.find((candidate) => candidate.machine === machine)
                  openedProjects.open(await projectOfFolder(machine, head?.name ?? null, folder))
                }}
                adding={machinesInfo}
                onClose={() => { setOpenProject(null) }}
              />
            )}
            {settingsSection && (
              <DesktopSettings
                section={settingsSection}
                onSection={setSettingsSection}
                preferences={preferences}
                onChange={setPreferences}
                systemReducedMotion={systemReducedMotion}
                systemDark={systemDark}
                onPreviewTheme={previewThemeSoon}
                onTestNotice={showTestNotice}
                updates={{ summary: updaterSummary(updater.state), status: updater.state.status, version: 'version' in updater.state ? updater.state.version : undefined, download: updater.state.status === 'downloading' ? { progress: updater.state.progress, transfer: updater.state.transfer } : undefined, onCheck: updater.check, onDownload: updater.download, onRestart: restartNow }}
                onShowWelcome={() => { setPreviewTheme(null); setSettingsSection(null); setWelcomeOpen(true) }}
                platform={platform}
                daemon={{ online, sessionCount: sessions.length }}
                appVersion={runningVersion}
                machines={machinesInfo}
                usage={usageInfo}
                onSignInAgent={signInAgent}
                github={{ onSignIn: signInGitHub, signInsEnded: gitHubSignInsEnded }}
                onChooseFolder={chooseStartFolder}
                onClose={() => { setPreviewTheme(null); setSettingsSection(null) }}
              />
            )}
            {/* Not while the service still runs the older version: the update is not finished, and its card says so. */}
            {updatedTo && !mismatch && <UpdatedNotice update={updatedTo} serviceFinishing={serviceFinishing} onDone={() => { setUpdatedTo(null) }} />}
            <UpdateWindow
              open={updateWindowOpen}
              onClose={() => { setUpdateWindowOpen(false) }}
              offer={updateOffer}
              service={serviceNotice}
              version={runningVersion}
              opensByItself={preferences.openUpdateWindow}
              onDownload={updater.download}
              onRestartNow={() => { setUpdateWindowOpen(false); restartNow() }}
              onRetry={updater.check}
              onSkip={(version) => { skipUpdate(version); setSkippedVersion(version) }}
              onStopOpening={stopOpeningUpdateWindow}
            />
            {restarting && (
              <div className="mx-restarting" role="status">
                <strong>Restarting Maiker</strong>
                <span>Reopening your layout. Your sessions never stopped.</span>
              </div>
            )}
    </>
  )
}
