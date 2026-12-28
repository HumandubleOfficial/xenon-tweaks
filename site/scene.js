// The logo in 3D at the top of the page: four metal blades around a spark. Plain WebGL, no library.
// Without WebGL the flat logo behind it stays.
'use strict';
(() => {
  const hero = document.getElementById('hero');
  const canvas = document.getElementById('scene');
  const gl = canvas.getContext('webgl', { alpha: true, antialias: true, premultipliedAlpha: true, powerPreference: 'low-power' });
  if (!gl) return;

  // ---- shapes, the same outline as src/logo.rs ----
  const BLADE = [[-1, -1], [-0.46, -1], [-0.12, -0.534], [-0.21, -0.21], [-0.358, -0.12]];
  const DEPTH = 0.17;
  const BEVEL = 0.045;

  /** Moves each edge of a convex outline inwards. */
  function inset(points, by) {
    const mid = points.reduce((m, p) => [m[0] + p[0] / points.length, m[1] + p[1] / points.length], [0, 0]);
    const lines = points.map((a, i) => {
      const b = points[(i + 1) % points.length];
      let n = [b[1] - a[1], a[0] - b[0]];
      const l = Math.hypot(...n);
      n = n.map((v) => v / l);
      if ((mid[0] - a[0]) * n[0] + (mid[1] - a[1]) * n[1] < 0) n = n.map((v) => -v);
      return [n[0], n[1], n[0] * a[0] + n[1] * a[1] + by];
    });
    return points.map((_, i) => {
      const [a, b, c] = lines[(i + points.length - 1) % points.length];
      const [d, e, f] = lines[i];
      const det = a * e - b * d;
      return [(c * e - b * f) / det, (a * f - c * d) / det];
    });
  }

  const solid = [];
  /** A flat triangle whose light side points away from `from`. */
  function triangle(a, b, c, from, blade) {
    const u = [0, 1, 2].map((k) => b[k] - a[k]);
    const v = [0, 1, 2].map((k) => c[k] - a[k]);
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    const l = Math.hypot(...n);
    const out = [0, 1, 2].reduce((s, k) => s + n[k] * (a[k] - from[k]), 0) < 0 ? -1 : 1;
    n = n.map((x) => (x / l) * out);
    for (const p of [a, b, c]) solid.push(...p, ...n, blade);
  }
  [[1, 1], [-1, 1], [-1, -1], [1, -1]].forEach(([mx, my], blade) => {
    // y points up here and down in the logo.
    const outer = BLADE.map(([x, y]) => [x * mx, -y * my]);
    const inner = inset(outer, BEVEL);
    const mid = [...outer.reduce((m, p) => [m[0] + p[0] / 5, m[1] + p[1] / 5], [0, 0]), 0];
    for (const side of [1, -1]) {
      const at = (p, z) => [p[0], p[1], z * side];
      for (let i = 0; i < 5; i++) {
        const j = (i + 1) % 5;
        if (i > 0 && i < 4) triangle(at(inner[0], DEPTH), at(inner[i], DEPTH), at(inner[j], DEPTH), mid, blade);
        const edge = [at(outer[i], DEPTH - BEVEL), at(outer[j], DEPTH - BEVEL), at(inner[i], DEPTH), at(inner[j], DEPTH)];
        triangle(edge[0], edge[1], edge[2], mid, blade);
        triangle(edge[1], edge[3], edge[2], mid, blade);
        const wall = [at(outer[i], DEPTH - BEVEL), at(outer[j], DEPTH - BEVEL), at(outer[i], 0), at(outer[j], 0)];
        triangle(wall[0], wall[1], wall[2], mid, blade);
        triangle(wall[1], wall[3], wall[2], mid, blade);
      }
    }
  });
  // The spark is a cut stone: eight outline points and a tip on both sides.
  const star = Array.from({ length: 8 }, (_, i) => {
    const r = i % 2 ? 0.115 : 0.62;
    return [Math.sin((i * Math.PI) / 4) * r, Math.cos((i * Math.PI) / 4) * r, 0];
  });
  star.forEach((p, i) => [0.17, -0.17].forEach((z) => triangle(p, star[(i + 1) % 8], [0, 0, z], [0, 0, 0], 4)));

  const DUST = 260;
  const dust = Float32Array.from({ length: DUST * 4 }, Math.random);

  // ---- shaders ----
  const PLACE = `
    uniform vec2 aspect, shift; uniform float zoom;
    vec4 place(vec3 p) {
      float w = 5.2 - p.z;
      return vec4(p.x * zoom * aspect.x + shift.x * w, p.y * zoom * aspect.y + shift.y * w, (w - 5.2) / 6.0 * w, w);
    }`;
  const programs = {
    solid: [`
      attribute vec3 pos, normal; attribute float blade;
      uniform mat3 turn; uniform vec4 apart; uniform float spark;
      varying vec3 at, n; varying float isSpark;
      ${PLACE}
      vec3 spin(vec3 v, vec3 a, float t) { return v * cos(t) + cross(a, v) * sin(t) + a * dot(a, v) * (1.0 - cos(t)); }
      void main() {
        vec3 p = pos, m = normal;
        isSpark = step(3.5, blade);
        if (blade < 3.5) {
          float s = blade < .5 ? apart.x : blade < 1.5 ? apart.y : blade < 2.5 ? apart.z : apart.w;
          vec2 dir = vec2(blade < .5 || blade > 2.5 ? -1. : 1., blade < 1.5 ? 1. : -1.);
          vec3 mid = vec3(dir * .55, 0.), axis = normalize(vec3(dir.y, -dir.x, .5));
          p = mid + spin(p - mid, axis, s * (1.7 + blade * .5));
          m = spin(m, axis, s * (1.7 + blade * .5));
          p += vec3(dir * 1.25, 1.1 - blade * .6) * s;
        } else p *= spark;
        at = turn * p; n = turn * m;
        gl_Position = place(at);
      }`, `
      precision mediump float;
      varying vec3 at, n; varying float isSpark;
      uniform vec3 slab; uniform float glow;
      // A dark studio with a lamp above, a strip light and the coloured page around it.
      vec3 studio(vec3 r) {
        vec3 c = mix(slab * .12, slab * 1.7, smoothstep(-.7, .9, r.y));
        c += vec3(1.5) * smoothstep(.62, .8, r.y) * smoothstep(-.9, -.1, r.z + .5);
        c += vec3(1.1) * smoothstep(.1, .0, abs(r.x - r.y * .35 - .42));
        c += slab * 2.2 * smoothstep(.16, .0, abs(r.x + r.y * .3 + .6));
        return c;
      }
      void main() {
        vec3 m = normalize(n), eye = normalize(vec3(0., 0., 5.2) - at), r = reflect(-eye, m);
        float edge = pow(1. - max(dot(m, eye), 0.), 4.);
        vec3 c;
        if (isSpark > .5) {
          c = vec3(1.05) * (.72 + .5 * max(dot(m, normalize(vec3(-.4, .7, .6))), 0.)) + studio(r) * .25 + glow * .6;
        } else {
          vec3 metal = mix(vec3(.16), slab * 1.8 + .06, .7);
          c = slab * .05 + studio(r) * mix(metal, vec3(1.), edge);
          vec3 to = vec3(0., 0., .3) - at;
          float d = dot(to, to);
          c += (vec3(.16) + slab * 2.4) * max(dot(m, normalize(to)), 0.) * (.17 + glow * .5) / (d + .06);
        }
        gl_FragColor = vec4(pow(1. - exp(-c * 1.35), vec3(.4545)), 1.);
      }`],
    // One square for the shadow behind the logo and for the light in front of it.
    flat: [`
      attribute vec2 corner; uniform float size; varying vec2 uv;
      ${PLACE}
      void main() { uv = corner * size; gl_Position = place(vec3(uv, 0.)); }`, `
      precision mediump float;
      varying vec2 uv; uniform float shadow, glow, ring, roll;
      void main() {
        float d = length(uv);
        if (shadow > .5) { gl_FragColor = vec4(0., 0., 0., .42 * smoothstep(1.9, .2, length(uv - vec2(.12, -.22)))); return; }
        vec2 q = mat2(cos(roll), -sin(roll), sin(roll), cos(roll)) * uv;
        float light = .34 * exp(-d * 3.2) + .5 * exp(-d * 11.);
        light += .5 * exp(-abs(q.y) * 55.) * exp(-abs(q.x) * 1.9) + .35 * exp(-abs(q.x) * 55.) * exp(-abs(q.y) * 2.4);
        light *= glow * smoothstep(2.6, 1.2, d);
        light += .5 * smoothstep(.14, 0., abs(d - ring * 2.7)) * (1. - ring) * step(.001, ring);
        gl_FragColor = vec4(vec3(light), 0.);
      }`],
    dust: [`
      attribute vec4 seed; uniform float time, ring, pixels; uniform mat3 turn; varying float light;
      ${PLACE}
      void main() {
        float r = .5 + seed.x * 3.4, a = seed.y * 6.283 + time * (.05 + .16 / r);
        vec3 p = vec3(cos(a) * r, (seed.z - .5) * 3.2 + sin(time * .3 + seed.w * 6.283) * .12, sin(a) * r * .8);
        float wave = 1. - smoothstep(0., .45, abs(length(p) - ring * 4.));
        p *= 1. + .16 * wave * step(.001, ring);
        gl_Position = place(mat3(.94, .2, 0., -.2, .94, 0., 0., 0., 1.) * p);
        float big = step(.93, seed.w);
        gl_PointSize = pixels * mix(5. + 9. * seed.w * seed.w, 70., big) / gl_Position.w;
        light = mix(.2 + .5 * seed.x, .06, big) * (.65 + .35 * sin(time * 1.3 + seed.y * 40.)) + wave * .4 * step(.001, ring) * (1. - big);
        // On wide pages the text stands on the left.
        if (shift.x > 0.) light *= smoothstep(-.35, .15, gl_Position.x / gl_Position.w);
      }`, `
      precision mediump float; varying float light; uniform float glow;
      void main() {
        float d = length(gl_PointCoord - .5) * 2.;
        gl_FragColor = vec4(vec3(light * min(glow, 1.) * smoothstep(1., .35, d)), 0.);
      }`],
  };

  function build([vertex, fragment]) {
    const program = gl.createProgram();
    for (const [kind, source] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
      const shader = gl.createShader(kind);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS) && !gl.isContextLost()) throw new Error(gl.getShaderInfoLog(shader));
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    const uniforms = {};
    for (let i = gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS) - 1; i >= 0; i--) {
      const { name } = gl.getActiveUniform(program, i);
      uniforms[name] = gl.getUniformLocation(program, name);
    }
    return { program, uniforms };
  }

  let shaders;
  let buffers;
  function setUp() {
    shaders = Object.fromEntries(Object.entries(programs).map(([name, code]) => [name, build(code)]));
    const buffer = (data) => {
      const b = gl.createBuffer();
      gl.bindBuffer(gl.ARRAY_BUFFER, b);
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
      return b;
    };
    buffers = { solid: buffer(new Float32Array(solid)), flat: buffer(new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1])), dust: buffer(dust) };
  }

  function use(name, layout) {
    const { program, uniforms } = shaders[name];
    gl.useProgram(program);
    gl.bindBuffer(gl.ARRAY_BUFFER, buffers[name]);
    const stride = layout.reduce((s, [, n]) => s + n, 0) * 4;
    let offset = 0;
    for (let i = 0; i < 3; i++) gl.disableVertexAttribArray(i);
    for (const [attribute, n] of layout) {
      const at = gl.getAttribLocation(program, attribute);
      gl.enableVertexAttribArray(at);
      gl.vertexAttribPointer(at, n, gl.FLOAT, false, stride, offset);
      offset += n * 4;
    }
    gl.uniform2f(uniforms.aspect, view.aspect, 1);
    gl.uniform2f(uniforms.shift, view.x, view.y);
    gl.uniform1f(uniforms.zoom, view.zoom);
    return uniforms;
  }

  // ---- state ----
  const still = () => document.documentElement.dataset.motion === 'still';
  let paused = still();
  let seen = true;
  let frame = 0;
  let sharpness = Math.min(devicePixelRatio || 1, 1.75);
  const view = { aspect: 1, x: 0, y: 0, zoom: 2 };
  const pointer = { x: 0, y: 0, tx: 0, ty: 0 };
  let slab = null;
  let slabTo = [0.4, 0, 0.03];
  let time = 0;
  let last = 0;
  let pulse = -1;
  let flashed = false;

  const ease = (t) => 1 - (1 - Math.min(Math.max(t, 0), 1)) ** 4;

  function readColour() {
    const hex = getComputedStyle(document.documentElement).getPropertyValue('--slab').trim().slice(1);
    slabTo = [0, 2, 4].map((i) => (parseInt(hex.slice(i, i + 2), 16) / 255) ** 2.2);
    slab = slab || slabTo.slice();
  }

  function resize() {
    const { width, height } = hero.getBoundingClientRect();
    canvas.width = Math.round(width * sharpness);
    canvas.height = Math.round(height * sharpness);
    view.aspect = height / width;
    const wide = innerWidth > 1000;
    view.zoom = wide ? Math.min(2.95, (width / height) * 1.5) : Math.min(1.25, (width / height) * 2);
    view.x = wide ? Math.min(0.46, 0.3 + width / 9000) : 0;
    view.y = wide ? 0 : 1 - 350 / height;
    gl.viewport(0, 0, canvas.width, canvas.height);
  }

  function draw() {
    const box = hero.getBoundingClientRect();
    const scrolled = paused ? 0 : Math.min(Math.max(-box.top / box.height, 0), 1);
    const built = paused ? 9 : time;
    // The blades arrive one after another, then the spark lights up.
    const apart = [0, 1, 2, 3].map((i) => (1 - ease((built - 0.15 - i * 0.13) / 1.25)) * 2.4 + scrolled * scrolled * (1.1 + i * 0.12) + kick());
    const spark = ease((built - 1.15) / 0.5);
    if (!flashed && built > 1.3) { flashed = true; if (!paused) pulse = 0; }
    const ring = pulse < 0 ? 0 : Math.min(pulse / 1.3, 1);
    const glow = spark * (1 + 0.06 * Math.sin(time * 2.1) + (pulse < 0 ? 0 : 0.9 * Math.exp(-pulse * 3.5)) + scrolled * 0.7);

    const yaw = 0.34 * Math.sin(time * 0.42 + 0.6) + pointer.x * 0.55 + scrolled * 1.5 + (1 - ease(built / 1.9)) * 1.6;
    const pitch = 0.12 * Math.sin(time * 0.31) - pointer.y * 0.38 + 0.08;
    const roll = scrolled * 0.5;
    const [a, b, c, d, e, f] = [Math.cos(yaw), Math.sin(yaw), Math.cos(pitch), Math.sin(pitch), Math.cos(roll), Math.sin(roll)];
    // Roll, then yaw, then pitch, stored column by column.
    const turn = [a * e, c * f + d * b * e, d * f - c * b * e, -a * f, c * e - d * b * f, d * e + c * b * f, b, -d * a, c * a];

    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.BLEND);

    gl.disable(gl.DEPTH_TEST);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    let u = use('flat', [['corner', 2]]);
    gl.uniform1f(u.size, 2);
    gl.uniform1f(u.shadow, 1);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);

    gl.enable(gl.DEPTH_TEST);
    u = use('solid', [['pos', 3], ['normal', 3], ['blade', 1]]);
    gl.uniformMatrix3fv(u.turn, false, turn);
    gl.uniform4fv(u.apart, apart);
    gl.uniform1f(u.spark, spark * (1 + 0.25 * Math.max(glow - 1.1, 0)));
    gl.uniform3fv(u.slab, slab);
    gl.uniform1f(u.glow, Math.max(glow - 1, 0) + spark * 0.12);
    gl.drawArrays(gl.TRIANGLES, 0, solid.length / 7);

    gl.depthMask(false);
    gl.blendFunc(gl.ONE, gl.ONE);
    u = use('dust', [['seed', 4]]);
    gl.uniform1f(u.time, time);
    gl.uniform1f(u.ring, ring < 1 ? ring : 0);
    gl.uniform1f(u.pixels, sharpness * Math.min(box.height / 600, 1.3) * 3);
    gl.uniform1f(u.glow, ease(built / 2));
    gl.drawArrays(gl.POINTS, 0, DUST);

    gl.disable(gl.DEPTH_TEST);
    u = use('flat', [['corner', 2]]);
    gl.uniform1f(u.size, 3);
    gl.uniform1f(u.shadow, 0);
    gl.uniform1f(u.glow, glow);
    gl.uniform1f(u.ring, ring < 1 ? ring : 0);
    gl.uniform1f(u.roll, -roll - yaw * 0.12);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    gl.depthMask(true);
  }

  /** The push the blades get from a pulse. */
  function kick() {
    return pulse < 0 ? 0 : 0.2 * Math.sin(Math.min(pulse * 5, Math.PI * 2)) * Math.exp(-pulse * 2.6);
  }

  let slow = 0;
  function step(now) {
    frame = 0;
    const gap = last ? (now - last) / 1000 : 0;
    last = now;
    const dt = Math.min(gap, 0.05);
    time += dt;
    if (pulse >= 0) pulse = pulse > 2 ? -1 : pulse + dt;
    pointer.x += (pointer.tx - pointer.x) * Math.min(dt * 5, 1);
    pointer.y += (pointer.ty - pointer.y) * Math.min(dt * 5, 1);
    slab = slab.map((v, i) => v + (slabTo[i] - v) * Math.min(dt * 6, 1));
    // A weak graphics chip gets fewer pixels instead of a slow page.
    slow = gap > 0.036 && gap < 0.3 ? slow + 1 : Math.max(slow - 0.5, 0);
    if (slow > 30 && sharpness > 0.6) { sharpness *= 0.75; slow = 0; resize(); }
    draw();
    wake();
  }

  function wake() {
    if (!frame && seen && !paused && !document.hidden) frame = requestAnimationFrame(step);
    if (!seen || paused || document.hidden) last = 0;
  }
  /** One picture without starting the animation. */
  function refresh() {
    if (paused) { slab = slabTo.slice(); requestAnimationFrame(draw); }
  }

  try { setUp(); } catch (e) { console.error(e); return; }
  hero.classList.add('has-scene');
  readColour();
  resize();
  new ResizeObserver(() => { resize(); refresh(); }).observe(hero);
  new IntersectionObserver(([entry]) => { seen = entry.isIntersecting; wake(); }).observe(hero);
  new MutationObserver(() => { readColour(); refresh(); }).observe(document.documentElement, { attributeFilter: ['data-look'] });
  document.addEventListener('visibilitychange', wake);
  hero.addEventListener('pointermove', (e) => {
    const box = hero.getBoundingClientRect();
    pointer.tx = ((e.clientX - box.left) / box.width) * 2 - 1;
    pointer.ty = 1 - ((e.clientY - box.top) / box.height) * 2;
  });
  hero.addEventListener('pointerleave', () => { pointer.tx = pointer.ty = 0; });
  hero.addEventListener('click', (e) => { if (!paused && !e.target.closest('a, button')) pulse = 0; });
  canvas.addEventListener('webglcontextlost', (e) => { e.preventDefault(); hero.classList.remove('has-scene'); paused = true; });
  canvas.addEventListener('webglcontextrestored', () => { setUp(); resize(); hero.classList.add('has-scene'); setPaused(still()); });

  function setPaused(value) {
    paused = value;
    pulse = -1;
    refresh();
    wake();
  }
  document.addEventListener('motion', () => {
    // Someone who starts the animations gets to see the logo come together.
    if (!still()) { time = 0; flashed = false; }
    setPaused(still());
  });
  setPaused(still());
})();
