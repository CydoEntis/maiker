import { useEffect, useState } from 'react'
import { Play } from 'lucide-react'
import { listenSharedSettings, requestSharedSettings, setSoundSetting, type SoundSettingKey } from '@/api/sharedSettings'
import { listSounds, playSound, SOUND_OFF, type SoundChoice } from '@/data/notificationSound'
import { IconButton } from '@/components/ui/icon-button'
import { Segmented, SegmentedItem } from '@/components/ui/radio-group'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { errorMessage } from '@/lib/error-message'
import { Card, Row } from './DesktopSettings'

type Said = Record<SoundSettingKey, string>

/** `[notify] volume`'s words, quietest first, as the daemon takes them. */
const VOLUMES: ReadonlyArray<readonly [string, string]> = [['quiet', 'Quiet'], ['normal', 'Normal'], ['loud', 'Loud']]

/**
 * The sound for an agent that needs you and for one that finished, and how loud they are. They are this computer's
 * daemon's (`[notify] sound_needs`, `sound_done` and `volume`), shared with the terminal app: the page shows what the
 * daemon says, asks it for a change, and shows the change only once the daemon says it. The play button beside each plays it
 * here, with the same player and from the same table the daemon plays from.
 */
export function SoundsSection() {
  const [said, setSaid] = useState<Said | null>(null)
  const [sounds, setSounds] = useState<SoundChoice[]>([])
  const [failure, setFailure] = useState<string | null>(null)
  // The picker whose sound is playing: its button waits until the sound has played.
  const [playing, setPlaying] = useState<string | null>(null)

  useEffect(() => {
    let stop: (() => void) | undefined
    let stopped = false
    void listenSharedSettings((shared) => {
      setSaid({ sound_needs: shared.sound_needs, sound_done: shared.sound_done, sound_volume: shared.sound_volume })
      setFailure(null)
    })
      .then((unlisten) => {
        if (stopped) unlisten()
        else stop = unlisten
        return Promise.all([requestSharedSettings(), listSounds().then(setSounds)])
      })
      .catch((error: unknown) => { setFailure(errorMessage(error, 'Could not read the sound settings')) })
    return () => {
      stopped = true
      stop?.()
    }
  }, [])

  const change = (key: SoundSettingKey, value: string) => {
    setFailure(null)
    setSoundSetting(key, value).catch((error: unknown) => { setFailure(errorMessage(error, 'Could not save that')) })
  }
  const play = (key: string, id: string) => {
    setFailure(null)
    setPlaying(key)
    playSound(id, said?.sound_volume ?? 'normal')
      .catch((error: unknown) => { setFailure(errorMessage(error, 'Could not play that')) })
      .finally(() => { setPlaying((current) => (current === key ? null : current)) })
  }
  const picker = (label: string, key: 'sound_needs' | 'sound_done') => {
    const picked = said?.[key] ?? ''
    // A word this app does not list (a newer build's) is shown as it is, never as a sound it knows.
    const known = picked === SOUND_OFF || sounds.some((sound) => sound.id === picked)
    return (
      <div className="mx-sound-picker">
        <Select value={picked} disabled={said === null || sounds.length === 0} onValueChange={(next) => { change(key, next) }}>
          <SelectTrigger aria-label={label}>
            <SelectValue>{picked === SOUND_OFF ? 'Off' : sounds.find((sound) => sound.id === picked)?.label ?? picked}</SelectValue>
          </SelectTrigger>
          <SelectContent>
            {sounds.map((sound) => <SelectItem key={sound.id} value={sound.id} text={sound.label} className="min-h-8" />)}
            <SelectItem value={SOUND_OFF} text="Off" className="min-h-8" />
            {!known && picked !== '' && <SelectItem value={picked} text={picked} className="min-h-8" disabled />}
          </SelectContent>
        </Select>
        <IconButton label={`Play ${label.toLowerCase()}`} disabled={said === null || picked === SOUND_OFF || !known || playing === key} onClick={() => { play(key, picked) }}><Play /></IconButton>
      </div>
    )
  }

  return (
    <Card title="Sounds" foot="Played by this window while it is open, and by the Maiker service when no window is. The terminal app uses the same choices.">
      <Row label="Needs you" detail="An agent stopped for an answer or an approval.">{picker('Needs you sound', 'sound_needs')}</Row>
      <Row label="Finished" detail="An agent you are not looking at finished its turn.">{picker('Finished sound', 'sound_done')}</Row>
      <Row label="Volume">
        <Segmented aria-label="Sound volume" disabled={said === null} value={said?.sound_volume ?? ''} onValueChange={(next) => { if (VOLUMES.some(([word]) => word === next)) change('sound_volume', next) }}>
          {VOLUMES.map(([word, text]) => <SegmentedItem key={word} value={word}>{text}</SegmentedItem>)}
        </Segmented>
      </Row>
      {said === null && failure === null && <p className="mx-scard-note">Waiting for the Maiker service to say them.</p>}
      {failure !== null && <p className="mx-commit-error" role="alert">{failure}</p>}
    </Card>
  )
}
