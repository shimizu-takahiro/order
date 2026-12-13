import { mount } from 'svelte';
import { loadAppearance } from './appearance';
import Settings from './Settings.svelte';
import './tokens.css';
import './settings.css';
import './settings-commands.css';

void loadAppearance();
mount(Settings, { target: document.querySelector('#app')! });
