import { mount } from 'svelte';
import { loadAppearance } from './appearance';
import Popup from './Popup.svelte';
import './glass.css';

void loadAppearance();
mount(Popup, { target: document.querySelector('#app')! });
