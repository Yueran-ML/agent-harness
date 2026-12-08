import ReactDOM from 'react-dom/client';
import '@fontsource-variable/figtree';
import '@fontsource-variable/jetbrains-mono';
import { initialSize } from '../size';
import { carryOldStorage } from '../app/oldNames';
import '../ui/tokens.css';
import '../ui/base.css';
import './scopes-window.css';
import { ScopesApp } from './ScopesApp';

// What Columbina kept in the storage of the window is read under the keys of Clavilux, before anything reads them.
try { carryOldStorage(localStorage); } catch { /* There is no storage: nothing was kept. */ }
// The size of type that was chosen in the main window holds here too.
document.documentElement.dataset.size = initialSize();

ReactDOM.createRoot(document.getElementById('root')!).render(<ScopesApp />);
