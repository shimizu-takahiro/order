import { mount } from 'svelte';
import { loadAppearance } from './appearance';
import Launcher from './Launcher.svelte';
import './glass.css';

void loadAppearance();
mount(Launcher, { target: document.querySelector('#app')! });
