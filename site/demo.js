// A clickable copy of the app. It only remembers what is switched on in this page and changes nothing on the PC.
'use strict';
const root = document.documentElement;
const IMPACT = { High: 'High impact', Medium: 'Medium impact', Low: 'Low impact', Unproven: 'Gain unproven' };
const WEIGHT = { High: 3, Medium: 2, Low: 1, Unproven: 1 };
const LABEL = { NVIDIA: 'NVIDIA driver', Deep: 'Deep tweaks' };
const EXTREME = 2;

/** Makes an element. Texts are set as text, never as HTML. */
function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (key.startsWith('on')) node.addEventListener(key.slice(2), value);
    else if (key === 'class') node.className = value;
    else if (value === true) node.setAttribute(key, '');
    else if (value !== false && value != null) node.setAttribute(key, value);
  }
  node.append(...children.filter((c) => c != null));
  return node;
}

const mark = () => document.querySelector('.brand svg').cloneNode(true);

let look = { hue: 'crimson', shade: matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark' };
function setLook(next) {
  look = { ...look, ...next };
  root.dataset.look = `${look.hue}-${look.shade}`;
}
setLook({});

const hero = document.getElementById('hero');
hero.addEventListener('pointermove', (e) => {
  const box = hero.getBoundingClientRect();
  hero.style.setProperty('--x', `${e.clientX - box.left}px`);
  hero.style.setProperty('--y', `${e.clientY - box.top}px`);
});

function start(data) {
  /** Tweak id to the chosen index. */
  const on = new Map();
  let page = 'Home';
  let preset = 1;
  /** Functions that bring the visible page up to date after a change. */
  let updates = [];

  const inPreset = (t) => t.presets.some((p) => p !== null);
  const missing = (p, tweaks) => tweaks.filter((t) => t.presets[p] !== null && on.get(t.id) !== t.presets[p]);
  const group = (name) => data.tweaks.filter((t) => t.group === name);
  const plural = (n) => `${n} ${n === 1 ? 'tweak' : 'tweaks'}`;

  const said = el('p', { class: 'said', role: 'status' });
  const say = (text) => { said.textContent = `${text} This is a demo, so your PC stays as it is.`; };
  const body = el('div');
  const view = el('div', { class: 'page', tabindex: '0', role: 'region', 'aria-label': 'Demo page' }, body, said);

  function changed(text) {
    if (text) say(text);
    updates.forEach((f) => f());
  }

  function row(t, mixed) {
    const extra = el('dl', { class: 'extra details', hidden: true, id: `d-${t.id}` });
    for (const [name, values] of t.details) extra.append(el('dt', {}, name), el('dd', {}, `Sets ${values.join(', ')}.`));
    const more = el('button', {
      class: 'more', type: 'button', 'aria-expanded': 'false', 'aria-controls': extra.id, 'aria-label': `What "${t.title}" changes`,
      onclick: () => { extra.hidden = !extra.hidden; more.setAttribute('aria-expanded', String(!extra.hidden)); },
    });
    const node = el('div', { class: 'row' });
    const set = (choice) => {
      if (choice === null) on.delete(t.id); else on.set(t.id, choice);
      changed(choice === null ? `Undid "${t.title}".` : `Changed "${t.title}".`);
    };
    const ask = el('div', { class: 'extra', hidden: true },
      el('button', { class: 'plain', type: 'button', onclick: () => { ask.hidden = true; set(0); control.focus(); } }, 'Change it anyway'), ' ',
      el('button', { class: 'plain', type: 'button', onclick: () => { ask.hidden = true; control.focus(); } }, 'Cancel'));
    let control;
    if (t.choices.length === 1) {
      control = el('button', {
        class: 'switch', type: 'button', role: 'switch', 'aria-label': t.title,
        onclick: () => {
          if (on.has(t.id)) set(null);
          else if (t.warning) { ask.hidden = false; ask.firstChild.focus(); }
          else set(0);
        },
      });
    } else {
      control = el('select', { 'aria-label': t.title, onchange: () => set(control.value === '' ? null : Number(control.value)) },
        el('option', { value: '' }, 'Not changed'), ...t.choices.map((c, i) => el('option', { value: i }, c)));
    }
    const notes = [mixed && (LABEL[t.group] || t.group), mixed && IMPACT[t.impact], t.restart && 'Needs restart', t.admin && 'Asks for admin'];
    node.append(
      el('div', {}, el('b', {}, t.title), ...notes.filter(Boolean).map((n) => el('small', {}, n)), el('p', {}, t.about),
        t.warning && el('p', { class: 'risk' }, t.warning)),
      el('div', { class: 'controls' }, control, more), ask, extra);
    updates.push(() => {
      const now = on.has(t.id);
      if (t.choices.length === 1) control.setAttribute('aria-checked', String(now));
      else control.value = now ? on.get(t.id) : '';
      node.classList.toggle('lit', now);
    });
    return node;
  }

  function home() {
    const count = el('b');
    const listed = data.tweaks.filter(inPreset);
    const board = el('div', { class: 'board' });
    const widest = Math.max(...data.groups.map((g) => listed.filter((t) => t.group === g).reduce((sum, t) => sum + WEIGHT[t.impact], 0)));
    let i = 0;
    for (const g of data.groups) {
      const tweaks = listed.filter((t) => t.group === g);
      const of = el('span', { class: 'of' });
      const cells = el('div', { class: 'cells', 'aria-hidden': 'true' });
      // One unit for all rows, so their lengths can be compared.
      cells.style.width = `${(tweaks.reduce((sum, t) => sum + WEIGHT[t.impact], 0) / widest) * 100}%`;
      for (const t of tweaks) {
        const cell = el('i', { title: t.title });
        cell.style.flexGrow = WEIGHT[t.impact];
        cell.style.setProperty('--i', i++);
        cells.append(cell);
        updates.push(() => {
          cell.classList.toggle('lit', on.has(t.id));
          cell.classList.toggle('next', !on.has(t.id) && t.presets[preset] !== null);
        });
      }
      updates.push(() => { of.textContent = `${tweaks.filter((t) => on.has(t.id)).length} of ${tweaks.length}`; });
      board.append(el('span', { class: 'name' }, g), cells, of);
    }
    const about = el('p');
    const go = el('button', {
      class: 'solid', type: 'button',
      onclick: () => {
        const slab = body.querySelector('.slab');
        const wave = el('span', { class: 'wave', 'aria-hidden': 'true', onanimationend: () => wave.remove() });
        wave.style.left = `${go.offsetLeft + go.offsetWidth / 2}px`;
        wave.style.top = `${go.offsetTop + go.offsetHeight / 2}px`;
        slab.append(wave);
        const todo = missing(preset, data.tweaks);
        todo.forEach((t) => on.set(t.id, t.presets[preset]));
        changed(todo.length ? `Turned on ${plural(todo.length)}.` : 'Everything in this preset is on already.');
      },
    }, 'Optimize');
    const tabs = data.presets.map(([name], p) => el('button', { type: 'button', onclick: () => { preset = p; changed(); } }, name));
    updates.push(() => {
      count.textContent = listed.filter((t) => on.has(t.id)).length;
      tabs.forEach((tab, p) => tab.setAttribute('aria-pressed', String(p === preset)));
      const left = missing(preset, data.tweaks).length;
      about.textContent = `${data.presets[preset][1]} ${left ? `${plural(left)} to apply.` : 'Fully applied.'}`;
    });
    body.append(
      el('div', { class: 'slab' },
        el('p', { class: 'count' }, count, ' ', el('span', {}, `of ${listed.length} tweaks on`)), board,
        el('div', { class: 'choose' }, el('div', { class: 'tabs', role: 'group', 'aria-label': 'Preset' }, ...tabs), go), about),
      el('div', { class: 'inner' },
        el('h4', {}, 'In the real app'),
        el('p', { class: 'muted' }, 'This part shows your processes, memory, temperatures and anything in your hardware that holds FPS back, such as slow memory or a cable in the wrong port.')));
  }

  function list(name) {
    const tweaks = group(name);
    const all = el('button', {
      class: 'solid', type: 'button',
      onclick: () => {
        const todo = missing(EXTREME, tweaks);
        todo.forEach((t) => on.set(t.id, t.presets[EXTREME]));
        changed(`Turned on ${plural(todo.length)}.`);
      },
    });
    updates.push(() => {
      const left = missing(EXTREME, tweaks).length;
      all.disabled = !left;
      all.textContent = left ? `Turn on all ${left}` : 'All on';
    });
    const inner = el('div', { class: 'inner' }, el('div', { class: 'head' }, el('h3', {}, LABEL[name] || name), all));
    for (const impact of Object.keys(IMPACT)) {
      const rows = tweaks.filter((t) => t.impact === impact);
      if (rows.length) inner.append(el('h4', {}, IMPACT[impact]), ...rows.map((t) => row(t, false)));
    }
    body.append(inner);
  }

  function restore() {
    const changedTweaks = data.tweaks.filter((t) => on.has(t.id));
    const title = el('h3', { tabindex: '-1' }, 'Restore');
    const undo = (ids, text) => {
      ids.forEach((id) => on.delete(id));
      show();
      changed(text);
      view.querySelector('h3').focus({ preventScroll: true });
    };
    body.append(el('div', { class: 'inner' },
      el('div', { class: 'head' }, title, changedTweaks.length
        ? el('button', { class: 'solid', type: 'button', onclick: () => undo([...on.keys()], 'Restored everything.') }, 'Restore everything') : null),
      el('p', { class: 'muted' }, changedTweaks.length
        ? `${plural(changedTweaks.length)} changed. The app keeps the original value of each one.`
        : 'Nothing is changed yet. Turn on a tweak and it shows up here.'),
      ...changedTweaks.map((t) => el('div', { class: 'row' },
        el('div', {}, el('b', {}, t.title), el('p', {}, t.choices.length > 1 ? t.choices[on.get(t.id)] : LABEL[t.group] || t.group)),
        el('button', { class: 'plain', type: 'button', 'aria-label': `Undo ${t.title}`, onclick: () => undo([t.id], `Undid "${t.title}".`) }, 'Undo')))));
  }

  function found(words) {
    const hits = data.tweaks.filter((t) => words.every((w) => `${t.title} ${t.about} ${t.group}`.toLowerCase().includes(w)));
    body.append(el('div', { class: 'inner' }, el('h3', {}, 'Search'),
      el('p', { class: 'muted', role: 'status' }, hits.length ? `${plural(hits.length)} found.` : 'No tweak matches. Try another word, such as "mouse" or "shadow".'),
      ...hits.map((t) => row(t, true))));
  }

  const search = el('input', { type: 'search', placeholder: 'Search tweaks', 'aria-label': 'Search tweaks', oninput: () => show() });
  const open = (name) => { page = name; search.value = ''; show(); };
  const pages = ['Home', ...data.groups, 'Restore'].map((name) => {
    const number = el('span');
    const button = el('button', { type: 'button', onclick: () => open(name) }, LABEL[name] || name, number);
    return { name, number, button };
  });

  function show() {
    updates = [() => pages.forEach(({ name, number }) => {
      if (data.groups.includes(name)) number.textContent = group(name).filter((t) => on.has(t.id)).length;
    })];
    body.replaceChildren();
    said.textContent = '';
    const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
    if (words.length) found(words);
    else if (page === 'Home') home();
    else if (page === 'Restore') restore();
    else list(page);
    pages.forEach(({ name, button }) => {
      if (words.length || name !== page) return button.removeAttribute('aria-current');
      button.setAttribute('aria-current', 'page');
      // On phones the pages are one long line.
      button.parentElement.scrollLeft = button.offsetLeft - button.parentElement.offsetLeft - 60;
    });
    view.scrollTop = 0;
    updates.forEach((f) => f());
  }

  const looks = [
    ['hue', 'crimson', 'Crimson'], ['hue', 'blue', 'Blue'], ['shade', 'dark', 'Dark'], ['shade', 'light', 'Light'],
  ].map(([key, value, label]) => {
    const swatch = key === 'hue';
    const button = el('button', {
      type: 'button', class: swatch ? `swatch ${value}` : '', 'aria-label': label,
      onclick: () => { setLook({ [key]: value }); looks.forEach((f) => f.sync()); },
    }, swatch ? '' : label);
    const sync = () => button.setAttribute('aria-pressed', String(look[key] === value));
    sync();
    return { button, sync };
  });

  document.getElementById('app').replaceChildren(
    el('div', { class: 'rail' },
      el('div', { class: 'brand' }, mark(), el('span', {}, el('b', {}, 'Xenon'), el('i', {}, 'Tweaks'))),
      search,
      el('nav', { class: 'pages', 'aria-label': 'Demo pages' }, ...pages.map((p) => p.button)),
      el('div', { class: 'looks', role: 'group', 'aria-label': 'Colours' }, ...looks.map((l) => l.button))),
    view);
  show();
  document.dispatchEvent(new CustomEvent('demo-ready', { detail: { data, open } }));
}

fetch('tweaks.json')
  .then((r) => { if (!r.ok) throw new Error(r.status); return r.json(); })
  .then(start)
  .catch((e) => {
    console.error(e);
    document.getElementById('app').replaceChildren(el('p', { class: 'loading' }, 'The demo did not load. Reload the page to try again.'));
  });
