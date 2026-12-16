import { mount } from 'svelte';
import './app.css';
import App from './App.svelte';
import { app } from './lib/state.svelte';

const target = document.getElementById('app')!;
mount(App, { target });
void app.init();
