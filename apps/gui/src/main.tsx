import './migrateStorageOnLoad.ts'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import '@fontsource-variable/geist/wght.css'
import '@fontsource-variable/geist-mono/wght.css'
import '@fontsource-variable/inter/wght.css'
import '@fontsource-variable/jetbrains-mono/wght.css'
import '@fontsource/ibm-plex-sans/latin-400.css'
import '@fontsource/ibm-plex-sans/latin-500.css'
import '@fontsource/ibm-plex-sans/latin-600.css'
import '@fontsource/fira-code/latin-400.css'
import '@fontsource/fira-code/latin-700.css'
import '@fontsource/ibm-plex-mono/latin-400.css'
import '@fontsource/ibm-plex-mono/latin-700.css'
import '@fontsource/source-code-pro/latin-400.css'
import '@fontsource/source-code-pro/latin-700.css'
import './index.css'
import './App.css'
import './material.css'
import './tokens.css'
import { Root } from './Root.tsx'
import ErrorBoundary from './components/ErrorBoundary.tsx'
import { watchProblems } from './features/problems/watchProblems.ts'

const root = document.getElementById('root')
if (!root) throw new Error('The app root element is missing')

watchProblems()

const queryClient = new QueryClient({
  defaultOptions: {
    // 'always': what is asked is the Maiker service on this computer. The library's own default pauses every read and
    // change while the computer has no internet, and a start would wait for it to come back.
    queries: { retry: 1, refetchOnWindowFocus: true, networkMode: 'always' },
    mutations: { networkMode: 'always' },
  },
})

createRoot(root).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <ErrorBoundary>
        <Root />
      </ErrorBoundary>
    </QueryClientProvider>
  </StrictMode>,
)
