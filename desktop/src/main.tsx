import ReactDOM from 'react-dom/client';
import '@fontsource-variable/figtree';
import '@fontsource-variable/jetbrains-mono';
import App from './app/App';
import { initialSize } from './size';
import { applyTheme, initialLook } from './themes';
import './ui/tokens.css';
import './ui/base.css';
import './ui/shell.css';
import './ui/conversation.css';
import './ui/composer.css';
import './ui/trace.css';
import './ui/workflows.css';
import './studio/Studio.css';

// The theme and the size of type are on the page before anything is drawn on it: a theme of the
// user's own as it looked when it was chosen last, before the shell has said what its file holds.
applyTheme(initialLook());
document.documentElement.dataset.size = initialSize();

ReactDOM.createRoot(document.getElementById('root')!).render(<App />);
