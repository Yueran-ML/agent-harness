import ReactDOM from 'react-dom/client';
import '@fontsource-variable/figtree';
import '@fontsource-variable/jetbrains-mono';
import { initialSize } from '../size';
import { applyTheme, initialLook } from '../themes';
import '../ui/tokens.css';
import '../ui/base.css';
import '../key/key.css';
import '../key/steps.css';
import { FeishuApp } from './FeishuApp';

// The theme and the size of type that were chosen in the main window hold here too, before anything
// is drawn: the window does not begin dark under a light theme until the shell has said which it is.
applyTheme(initialLook());
document.documentElement.dataset.size = initialSize();

ReactDOM.createRoot(document.getElementById('root')!).render(<FeishuApp />);
