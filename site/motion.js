// Decides whether the page moves, and adds depth to the parts below the top: the stack of tweak groups, the demo window tipping up, and pictures that tilt.
'use strict';
(() => {
  const root = document.documentElement;
  const pause = document.getElementById('pause');
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  const still = () => root.dataset.motion === 'still';
  // Windows can ask pages to keep still. The button overrules it, and this browser remembers that.
  let chosen = null;
  try { chosen = localStorage.getItem('motion'); } catch { /* storage is off */ }
  function setMotion(value) {
    root.dataset.motion = value;
    pause.textContent = still() ? 'Play animations' : 'Pause animations';
    document.dispatchEvent(new Event('motion'));
  }
  pause.hidden = false;
  pause.addEventListener('click', () => {
    chosen = still() ? 'on' : 'still';
    try { localStorage.setItem('motion', chosen); } catch { /* storage is off */ }
    setMotion(chosen);
  });
  calm.addEventListener('change', () => { if (!chosen) setMotion(calm.matches ? 'still' : 'on'); });
  setMotion(chosen === 'on' || chosen === 'still' ? chosen : calm.matches ? 'still' : 'on');

  const ABOUT = {
    Fortnite: 'Rendering mode, Reflex, FPS limit, shadows and the other game settings.',
    Windows: 'Refresh rate, Game Mode, power plan and how Windows treats games.',
    NVIDIA: "The driver's own Fortnite profile. Other games stay as they are.",
    Network: 'Background downloads, Wi-Fi and network card settings.',
    Debloat: 'Tracking, ads, Windows AI and services that run without you.',
    Deep: 'Registry, hidden power values and the scheduler.',
  };
  const stack = document.getElementById('stack');
  const app = document.getElementById('app');

  document.addEventListener('demo-ready', ({ detail: { data, open } }) => {
    const plates = document.createElement('div');
    plates.className = 'plates';
    plates.setAttribute('aria-hidden', 'true');
    const list = document.createElement('ul');
    list.className = 'layers';
    data.groups.forEach((name, i) => {
      const tweaks = data.tweaks.filter((t) => t.group === name);
      const plate = document.createElement('div');
      plate.className = 'plate';
      plate.style.setProperty('--n', data.groups.length - 1 - i);
      for (const t of tweaks) {
        const cell = document.createElement('i');
        cell.className = t.impact.toLowerCase();
        plate.append(cell);
      }
      plates.append(plate);

      const button = document.createElement('button');
      button.type = 'button';
      const title = document.createElement('b');
      title.textContent = name;
      const count = document.createElement('span');
      count.textContent = `${tweaks.length} tweaks`;
      const about = document.createElement('small');
      about.textContent = ABOUT[name];
      button.append(title, count, about);
      const pick = (on) => { plate.classList.toggle('picked', on); plates.classList.toggle('picking', on); };
      for (const [event, on] of [['pointerenter', true], ['focus', true], ['pointerleave', false], ['blur', false]]) button.addEventListener(event, () => pick(on));
      button.addEventListener('click', () => { open(name); document.getElementById('demo').scrollIntoView(); });
      const item = document.createElement('li');
      item.append(button);
      list.append(item);
    });
    stack.replaceChildren(plates, list);
    onScroll();
  });

  /** 0 when the top of `node` enters the window from below, 1 when it is `until` of the way up. */
  function progress(node, until) {
    const top = node.getBoundingClientRect().top;
    return Math.min(Math.max((innerHeight - top) / (innerHeight * until), 0), 1);
  }

  let waiting = false;
  function onScroll() {
    if (waiting) return;
    waiting = true;
    requestAnimationFrame(() => {
      waiting = false;
      const smooth = (t) => t * t * (3 - 2 * t);
      stack.style.setProperty('--open', still() ? 1 : smooth(progress(stack, 0.75)).toFixed(3));
      const tip = still() || innerWidth <= 800 ? 0 : 1 - smooth(progress(app, 0.7));
      // No transform at rest, so text stays sharp and select boxes open in the right place.
      app.style.transform = tip < 0.002 ? '' : `perspective(1500px) rotateX(${(tip * 24).toFixed(2)}deg) scale(${(1 - tip * 0.07).toFixed(4)})`;
    });
  }
  addEventListener('scroll', onScroll, { passive: true });
  addEventListener('resize', onScroll);
  document.addEventListener('motion', onScroll);
  onScroll();

  for (const picture of document.querySelectorAll('.shots .tilt')) {
    picture.addEventListener('pointermove', (e) => {
      if (still() || e.pointerType === 'touch') return;
      const box = picture.parentElement.getBoundingClientRect();
      const x = (e.clientX - box.left) / box.width;
      const y = Math.min((e.clientY - box.top) / picture.offsetHeight, 1);
      picture.style.transform = `perspective(900px) rotateX(${(0.5 - y) * 9}deg) rotateY(${(x - 0.5) * 11}deg) translateZ(14px)`;
      picture.style.setProperty('--x', `${x * 100}%`);
      picture.style.setProperty('--y', `${y * 100}%`);
    });
    picture.addEventListener('pointerleave', () => { picture.style.transform = ''; });
  }
})();
