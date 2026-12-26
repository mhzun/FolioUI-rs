/* ==========================================================================
   FolioUI · 前端基库  v1.0（可选）
   --------------------------------------------------------------------------
   提供 RPC、Toast、模态、主题、自定义品牌色、格式化、通用增量列表（含 FLIP）、
   折叠分区、浮层提示、下拉菜单、选项卡、拖动条。

   用法：  <script src="folio.js"></script>  →  window.Folio
   一行接线：  Folio.init();
   ========================================================================== */
(() => {
  'use strict';

  const doc = document;
  const root = doc.documentElement;

  /* ==========================================================================
     宿主通信
     ========================================================================== */
  const webview2 = window.chrome && window.chrome.webview;

  const pending = new Map();
  let seq = 0;

  if (webview2) {
    webview2.addEventListener('message', (e) => {
      const msg = e.data;
      if (!msg) return;

      // 服务端主动推送：{ type: "state" | "event", data, name }
      if (msg.type && typeof msg.id !== 'number') {
        if (msg.type === 'state') Folio._stateListeners.forEach((fn) => fn(msg.data));
        if (msg.type === 'event') Folio._eventListeners.forEach((fn) => fn(msg.name, msg.data));
        return;
      }

      if (typeof msg.id !== 'number') return;
      const task = pending.get(msg.id);
      if (!task) return;
      pending.delete(msg.id);
      msg.ok ? task.resolve(msg.data) : task.reject(new Error(msg.error || '未知错误'));
    });
  }

  /**
   * 调用宿主。默认支持 WebView2；其它宿主（Electron / Tauri / HTTP）
   * 通过 Folio.transport = async (type, data) => result 覆盖。
   */
  async function rpc(type, data = null, timeout = 30000) {
    if (Folio.transport) return Folio.transport(type, data);
    if (!webview2) throw new Error('当前环境没有宿主桥，请设置 Folio.transport');

    const id = ++seq;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error('调用超时：' + type));
      }, timeout);

      pending.set(id, {
        resolve: (v) => { clearTimeout(timer); resolve(v); },
        reject: (err) => { clearTimeout(timer); reject(err); }
      });

      webview2.postMessage({ id, type, data });
    });
  }

  /* ==========================================================================
     主题
     ========================================================================== */
  const THEME_KEY = 'folio.theme';
  const themeListeners = [];
  let mediaQuery = null;

  const theme = {
    /** 当前主题名（'light' / 'dark' / 自定义名） */
    get() {
      return root.getAttribute('data-folio-theme') || 'light';
    },

    /** 设置主题。任何字符串都接受，方便加自己的主题 */
    set(name) {
      const value = String(name || 'light');

      // 切主题的那一帧禁掉过渡，避免整屏颜色一起慢速淡入
      root.classList.add('f-theme-switching');
      root.setAttribute('data-folio-theme', value);
      // 强制一次样式计算，确保属性生效后再放开过渡
      void root.offsetHeight;
      requestAnimationFrame(() => {
        requestAnimationFrame(() => root.classList.remove('f-theme-switching'));
      });

      try { localStorage.setItem(THEME_KEY, value); } catch { /* 隐私模式忽略 */ }
      themeListeners.forEach((fn) => fn(value));
      return value;
    },

    toggle() {
      return theme.set(theme.get() === 'dark' ? 'light' : 'dark');
    },

    /** 订阅主题变化，返回取消函数 */
    onChange(fn) {
      themeListeners.push(fn);
      return () => {
        const i = themeListeners.indexOf(fn);
        if (i >= 0) themeListeners.splice(i, 1);
      };
    },

    /**
     * 启动时调用。
     * @param {boolean} followSystem 没有存过偏好时是否跟随系统
     */
    init(followSystem = false) {
      let saved = null;
      try { saved = localStorage.getItem(THEME_KEY); } catch { /* 忽略 */ }
      if (saved) return theme.set(saved);

      if (!followSystem) return theme.set('light');
      return theme.set(theme.system() ? 'dark' : 'light');
    },

    /** 系统当前是否深色 */
    system() {
      return !!(window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches);
    },

    /** 持续跟随系统（用户手动切过后自动停用） */
    followSystem() {
      if (!window.matchMedia) return;
      if (mediaQuery) mediaQuery.removeEventListener('change', onSystemChange);
      mediaQuery = window.matchMedia('(prefers-color-scheme: dark)');
      mediaQuery.addEventListener('change', onSystemChange);
      onSystemChange();
    }
  };

  function onSystemChange(e) {
    theme.set(e.matches ? 'dark' : 'light');
  }

  /* ==========================================================================
     密度：default / compact（令牌在 CSS 里，这里只负责读写与持久化）
     ========================================================================== */
  const DENSITY_KEY = 'folio.density';

  const density = {
    /** 当前密度名，未设置时为 'default' */
    get() {
      return root.getAttribute('data-f-density') || 'default';
    },

    /** 设置密度；'default' 会移除属性 */
    set(name) {
      const value = String(name || 'default');
      if (value === 'default') root.removeAttribute('data-f-density');
      else root.setAttribute('data-f-density', value);
      try { localStorage.setItem(DENSITY_KEY, value); } catch { /* 隐私模式忽略 */ }
      return value;
    },

    /** 启动时从 localStorage 恢复 */
    init() {
      let saved = null;
      try { saved = localStorage.getItem(DENSITY_KEY); } catch { /* 忽略 */ }
      return saved ? density.set(saved) : density.get();
    },

    /** 恢复默认并清除偏好 */
    reset() {
      try { localStorage.removeItem(DENSITY_KEY); } catch { /* 忽略 */ }
      root.removeAttribute('data-f-density');
      return 'default';
    }
  };

  /* ==========================================================================
     自定义品牌色
     ========================================================================== */
  const BRAND_KEY = 'folio.brand';
  const BRAND_TOKENS = [
    '--f-brand-1', '--f-brand-2', '--f-brand', '--f-brand-grad',
    '--f-brand-soft', '--f-brand-line', '--f-brand-ring', '--f-brand-ink',
    '--f-brand-solid', '--f-btn-primary-ink', '--f-shadow-brand'
  ];
  let currentBrand = null;
  const brandListeners = [];

  const clamp = (v, min, max) => Math.max(min, Math.min(max, v));

  function parseColor(value, seen) {
    if (Array.isArray(value)) return value.map((item) => parseColor(item));
    if (typeof value !== 'string') return null;
    const v = value.trim().toLowerCase();
    if (!v) return null;

    // 防止 oklch() / lab() / color() 在浏览器原样回显时递归死循环
    seen = seen || new Set();
    if (seen.has(v)) return null;
    seen.add(v);

    let m = v.match(/^#([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/);
    if (m) {
      let h = m[1];
      if (h.length === 3 || h.length === 4) h = h.split('').map((c) => c + c).join('');
      return [
        parseInt(h.slice(0, 2), 16),
        parseInt(h.slice(2, 4), 16),
        parseInt(h.slice(4, 6), 16)
      ];
    }

    m = v.match(/^rgba?\(([^)]+)\)$/);
    if (m) {
      const parts = m[1].split(/[\s,/]+/).filter(Boolean);
      const nums = parts.slice(0, 3).map(Number);
      if (nums.length === 3 && nums.every((n) => Number.isFinite(n))) {
        return nums.map((n) => clamp(Math.round(n), 0, 255));
      }
    }

    m = v.match(/^hsla?\(([^)]+)\)$/);
    if (m) {
      const parts = m[1].split(/[\s,/]+/).filter(Boolean);
      const h = parseFloat(parts[0]);
      const s = parseFloat(parts[1]);
      const l = parseFloat(parts[2]);
      if ([h, s, l].every(Number.isFinite)) {
        return hslToRgb([h, s <= 1 ? s * 100 : s, l <= 1 ? l * 100 : l]);
      }
    }

    // 颜色名、var() 等先交给浏览器解析
    let computed = '';
    try {
      const probe = doc.createElement('span');
      probe.style.color = v;
      if (!probe.style.color) return null;
      doc.body.appendChild(probe);
      computed = getComputedStyle(probe).color;
      probe.remove();
    } catch { /* 继续走 canvas 兜底 */ }

    const parsed = computed ? parseColor(computed, seen) : null;
    if (parsed) return parsed;

    // oklch() / lab() / color() 等现代色函数：用 canvas 转 sRGB
    try {
      const canvas = doc.createElement('canvas');
      canvas.width = 1;
      canvas.height = 1;
      const ctx = canvas.getContext && canvas.getContext('2d');
      if (!ctx) return null;
      ctx.fillStyle = 'rgba(0, 0, 0, 0)';
      ctx.fillStyle = v;
      if (!ctx.fillStyle || ctx.fillStyle === 'rgba(0, 0, 0, 0)') return null;
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillRect(0, 0, 1, 1);
      const data = ctx.getImageData(0, 0, 1, 1).data;
      return [data[0], data[1], data[2]];
    } catch {
      return null;
    }
  }

  function rgbToHex(rgb) {
    return '#' + rgb.map((v) => clamp(Math.round(v), 0, 255).toString(16).padStart(2, '0')).join('');
  }

  function rgba(rgb, alpha) {
    return 'rgba(' + rgb.map((v) => Math.round(v)).join(', ') + ', ' + alpha + ')';
  }

  function shade(rgb, amount) {
    return rgb.map((v) => Math.round(v * (1 - amount)));
  }

  function tint(rgb, amount) {
    return rgb.map((v) => Math.round(v + (255 - v) * amount));
  }

  function rgbToHsl(rgb) {
    const r = rgb[0] / 255;
    const g = rgb[1] / 255;
    const b = rgb[2] / 255;
    const max = Math.max(r, g, b);
    const min = Math.min(r, g, b);
    const l = (max + min) / 2;
    let h = 0;
    let s = 0;

    if (max !== min) {
      const d = max - min;
      s = l > .5 ? d / (2 - max - min) : d / (max + min);
      if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
      else if (max === g) h = (b - r) / d + 2;
      else h = (r - g) / d + 4;
      h /= 6;
    }

    return [h * 360, s * 100, l * 100];
  }

  function hslToRgb(hsl) {
    let h = ((hsl[0] % 360) + 360) % 360 / 360;
    const s = clamp(hsl[1], 0, 100) / 100;
    const l = clamp(hsl[2], 0, 100) / 100;

    if (s === 0) {
      const v = Math.round(l * 255);
      return [v, v, v];
    }

    const q = l < .5 ? l * (1 + s) : l + s - l * s;
    const p = 2 * l - q;
    const hue = (t) => {
      if (t < 0) t += 1;
      if (t > 1) t -= 1;
      if (t < 1 / 6) return p + (q - p) * 6 * t;
      if (t < 1 / 2) return q;
      if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
      return p;
    };

    return [hue(h + 1 / 3), hue(h), hue(h - 1 / 3)].map((v) => Math.round(v * 255));
  }

  function luminance(rgb) {
    const c = rgb.map((v) => {
      const x = v / 255;
      return x <= .03928 ? x / 12.92 : Math.pow((x + .055) / 1.055, 2.4);
    });
    return .2126 * c[0] + .7152 * c[1] + .0722 * c[2];
  }

  function contrast(a, b) {
    const l1 = luminance(a);
    const l2 = luminance(b);
    return (Math.max(l1, l2) + .05) / (Math.min(l1, l2) + .05);
  }

  function autoInk(from, to, aa = false) {
    const darkInk = [32, 18, 6];
    const white = [255, 255, 255];
    const w = Math.min(contrast(from, white), contrast(to, white));
    const d = Math.min(contrast(from, darkInk), contrast(to, darkInk));
    const whiteMin = aa ? 4.5 : 2.5;

    // 普通模式放宽白字阈值，保持橙 / 蓝等品牌色的常规观感；
    // AA 模式只在真正达到 4.5:1 时才用白字，否则选对比度更高的深字。
    if (w >= whiteMin) return '#ffffff';
    if (d >= 4.5) return rgbToHex(darkInk);
    return w >= d ? '#ffffff' : rgbToHex(darkInk);
  }

  function derivePair(rgb) {
    const [h, s, l] = rgbToHsl(rgb);
    const sat = clamp(s, 0, 92);
    return {
      from: hslToRgb([h, sat, clamp(l + 10, 28, 78)]),
      to: hslToRgb([h, sat, clamp(l - 4, 20, 66)])
    };
  }

  function normalizeBrand(value, ink, aa = false) {
    let from;
    let to;
    let base;

    if (Array.isArray(value) && value.length >= 2) {
      from = parseColor(value[0]);
      to = parseColor(value[1]);
      if (!from || !to) return null;
      base = to;
    } else {
      base = parseColor(value);
      if (!base) return null;
      const pair = derivePair(base);
      from = pair.from;
      to = pair.to;
    }

    const inkRgb = ink ? parseColor(ink) : null;
    return {
      input: Array.isArray(value) ? value.slice(0, 2) : String(value),
      from,
      to,
      base,
      ink: inkRgb,
      aa: !!aa,
      name: ''
    };
  }

  function applyBrand(entry) {
    if (!entry) return;
    const dark = theme.get() === 'dark';
    const from = entry.from;
    const to = entry.to;
    const base = entry.base || to;
    const set = (name, value) => root.style.setProperty(name, value);

    set('--f-brand-1', rgbToHex(from));
    set('--f-brand-2', rgbToHex(to));
    set('--f-brand', rgbToHex(base));
    set('--f-brand-grad', 'linear-gradient(135deg, ' + rgbToHex(from) + ' 0%, ' + rgbToHex(to) + ' 100%)');
    set('--f-brand-soft', rgba(base, dark ? .18 : .12));
    set('--f-brand-line', rgba(base, dark ? .38 : .26));
    set('--f-brand-ring', rgba(base, dark ? .34 : .28));
    set('--f-brand-ink', rgbToHex(dark ? tint(base, .58) : shade(base, .42)));
    set('--f-brand-solid', rgbToHex(dark ? shade(to, .06) : shade(to, .12)));
    set('--f-btn-primary-ink', entry.ink ? rgbToHex(entry.ink) : autoInk(from, to, entry.aa));
    set('--f-shadow-brand', '0 8px 22px ' + rgba(to, dark ? .34 : .24));
  }

  const brand = {
    /**
     * 设置自定义主色。
     * @param {string|string[]} input 单色会自动派生渐变；双色数组会直接使用
     * @param {{name?:string, ink?:string, aa?:boolean, remember?:boolean}} options
     */
    set(input, options = {}) {
      const opts = options || {};
      const entry = normalizeBrand(input, opts.ink, opts.aa);
      if (!entry) return null;

      entry.name = opts.name || '';
      currentBrand = entry;
      applyBrand(entry);
      if (opts.remember !== false) brand.persist();

      const info = brand.get();
      brandListeners.forEach((fn) => fn(info));
      return info;
    },

    /** 当前自定义主色；未设置时返回 null */
    get() {
      if (!currentBrand) return null;
      return {
        color: rgbToHex(currentBrand.base || currentBrand.to),
        from: rgbToHex(currentBrand.from),
        to: rgbToHex(currentBrand.to),
        name: currentBrand.name || '',
        value: currentBrand.input,
        ink: currentBrand.ink ? rgbToHex(currentBrand.ink) : '',
        aa: !!currentBrand.aa
      };
    },

    /** 当前主色的对比度读数与 AA 状态 */
    inspect() {
      const s = getComputedStyle(root);
      const from = parseColor(s.getPropertyValue('--f-brand-1')) || [229, 115, 15];
      const to = parseColor(s.getPropertyValue('--f-brand-2')) || [220, 106, 18];
      const ink = parseColor(s.getPropertyValue('--f-btn-primary-ink')) || [255, 255, 255];
      const info = brand.get();
      const minWhite = Math.min(contrast(from, [255, 255, 255]), contrast(to, [255, 255, 255]));
      const minDark = Math.min(contrast(from, [32, 18, 6]), contrast(to, [32, 18, 6]));
      const minCurrent = Math.min(contrast(from, ink), contrast(to, ink));

      return {
        custom: !!currentBrand,
        name: info ? info.name : '',
        value: info ? info.value : null,
        color: info ? info.color : rgbToHex(to),
        from: rgbToHex(from),
        to: rgbToHex(to),
        ink: rgbToHex(ink),
        aa: info ? info.aa : false,
        contrast: {
          white: minWhite,
          dark: minDark,
          current: minCurrent
        },
        passAA: minCurrent >= 4.5
      };
    },

    /** 把当前品牌令牌输出为可直接复制的 CSS */
    css() {
      const s = getComputedStyle(root);
      const body = BRAND_TOKENS
        .map((name) => '  ' + name + ': ' + s.getPropertyValue(name).trim() + ';')
        .join('\n');
      return ':root {\n' + body + '\n}';
    },

    /** 导出主题方案，便于保存 / 分享 */
    export() {
      if (!currentBrand) return null;
      return {
        name: currentBrand.name || '',
        value: currentBrand.input,
        ink: currentBrand.ink ? rgbToHex(currentBrand.ink) : '',
        aa: !!currentBrand.aa,
        theme: theme.get()
      };
    },

    /** 把当前主色写入 localStorage */
    persist() {
      if (!currentBrand) return false;
      try {
        localStorage.setItem(BRAND_KEY, JSON.stringify(brand.export()));
        return true;
      } catch { return false; }
    },

    /** 恢复 CSS 默认主色 */
    reset() {
      currentBrand = null;
      BRAND_TOKENS.forEach((name) => root.style.removeProperty(name));
      try { localStorage.removeItem(BRAND_KEY); } catch { /* 隐私模式忽略 */ }
      brandListeners.forEach((fn) => fn(null));
      return true;
    },

    /** 启动时恢复用户保存的主色 */
    init() {
      let saved = null;
      try {
        const raw = localStorage.getItem(BRAND_KEY);
        if (raw) saved = JSON.parse(raw);
      } catch { /* 忽略 */ }
      if (!saved) return null;
      return brand.set(saved.value || saved, {
        name: saved.name || '',
        ink: saved.ink || '',
        aa: !!saved.aa,
        remember: false
      });
    },

    /** 订阅主色变化，返回取消函数 */
    onChange(fn) {
      brandListeners.push(fn);
      return () => {
        const i = brandListeners.indexOf(fn);
        if (i >= 0) brandListeners.splice(i, 1);
      };
    }
  };

  // 主题切换时重算深色所需的 alpha / ink，避免串色
  theme.onChange(() => {
    if (currentBrand) {
      applyBrand(currentBrand);
      brandListeners.forEach((fn) => fn(brand.get()));
    }
  });

  /* ==========================================================================
     Toast
     ========================================================================== */
  let toastWrap = null;
  const MAX_TOASTS = 4;

  function ensureToastWrap() {
    if (toastWrap && toastWrap.isConnected) return toastWrap;
    toastWrap = doc.querySelector('.f-toast-wrap');
    if (!toastWrap) {
      toastWrap = doc.createElement('div');
      toastWrap.className = 'f-toast-wrap';
      toastWrap.setAttribute('role', 'status');
      toastWrap.setAttribute('aria-live', 'polite');
      toastWrap.setAttribute('aria-atomic', 'false');
      doc.body.appendChild(toastWrap);
    }
    return toastWrap;
  }

  /**
   * 轻提示。
   * @param {string} message
   * @param {'success'|'warn'|'danger'|'info'} kind
   * @param {number} ms 停留时长
   */
  function toast(message, kind = 'success', ms = 2400) {
    const wrap = ensureToastWrap();

    // 超出上限先收掉最早的
    const alive = wrap.querySelectorAll('.f-toast:not(.is-out)');
    if (alive.length >= MAX_TOASTS) dismissToast(alive[0]);

    const el = doc.createElement('div');
    el.className = 'f-toast' + (kind && kind !== 'success' ? ' f-toast--' + kind : ' f-toast--success');

    const dot = doc.createElement('span');
    dot.className = 'f-toast__dot';
    const text = doc.createElement('span');
    text.textContent = message;

    el.append(dot, text);
    wrap.appendChild(el);

    let timer = setTimeout(() => dismissToast(el), ms);
    // 鼠标停留时暂停计时
    el.addEventListener('mouseenter', () => clearTimeout(timer));
    el.addEventListener('mouseleave', () => { timer = setTimeout(() => dismissToast(el), 1200); });
    el.addEventListener('click', () => dismissToast(el));

    return el;
  }

  function dismissToast(el) {
    if (!el || el.classList.contains('is-out')) return;
    el.classList.add('is-out');
    setTimeout(() => el.remove(), 220);
  }

  /* ==========================================================================
     模态
     ========================================================================== */
  const FOCUSABLE = [
    'a[href]', 'button:not([disabled])', 'input:not([disabled])',
    'select:not([disabled])', 'textarea:not([disabled])',
    '[tabindex]:not([tabindex="-1"])'
  ].join(',');

  let openModals = 0;

  /**
   * Folio.modal({
   *   title, body: 'HTML 字符串' | Node,
   *   confirmText, cancelText,
   *   size: 'sm' | 'md' | 'lg',
   *   danger: true,                       // 确认键变危险样式
   *   dismissible: true,                  // 点遮罩 / Esc 是否可关
   *   onConfirm: () => boolean | void     // 返回 false 不关闭；支持 async
   *   onCancel
   * })
   * @returns {{ close: Function, body: HTMLElement, box: HTMLElement }}
   */
  function modal(options = {}) {
    const opener = doc.activeElement;

    const mask = doc.createElement('div');
    mask.className = 'f-modal-mask';

    const box = doc.createElement('div');
    box.className = 'f-modal' + (options.size && options.size !== 'md' ? ' f-modal--' + options.size : '');
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');

    const head = doc.createElement('div');
    head.className = 'f-modal__head';
    const title = doc.createElement('h3');
    title.className = 'f-modal__title';
    title.id = 'f-modal-title-' + (++seq);
    title.textContent = options.title || '';
    box.setAttribute('aria-labelledby', title.id);

    const close = doc.createElement('button');
    close.className = 'f-btn f-btn--icon f-btn--sm f-btn--ghost';
    close.type = 'button';
    close.setAttribute('aria-label', '关闭');
    close.textContent = '✕';
    head.append(title, close);

    const body = doc.createElement('div');
    body.className = 'f-modal__body';
    if (typeof options.body === 'string') body.innerHTML = options.body;
    else if (options.body instanceof Node) body.appendChild(options.body);

    const foot = doc.createElement('div');
    foot.className = 'f-modal__foot';
    const cancel = doc.createElement('button');
    cancel.className = 'f-btn';
    cancel.type = 'button';
    cancel.textContent = options.cancelText || '取消';
    const confirm = doc.createElement('button');
    confirm.className = 'f-btn ' + (options.danger ? 'f-btn--danger' : 'f-btn--primary');
    confirm.type = 'button';
    confirm.textContent = options.confirmText || '确定';
    foot.append(cancel, confirm);

    box.append(head, body, foot);
    mask.appendChild(box);
    doc.body.appendChild(mask);

    // 打开时锁滚动
    if (openModals++ === 0) {
      doc.body.dataset.fScrollLock = doc.body.style.overflow || '';
      doc.body.style.overflow = 'hidden';
    }

    let closed = false;

    function closeModal() {
      if (closed) return;
      closed = true;

      doc.removeEventListener('keydown', onKeydown, true);
      mask.remove();

      if (--openModals === 0) {
        doc.body.style.overflow = doc.body.dataset.fScrollLock || '';
        delete doc.body.dataset.fScrollLock;
      }
      // 焦点还给触发者
      if (opener && opener.focus && doc.contains(opener)) opener.focus();
    }

    function onKeydown(e) {
      if (e.key === 'Escape' && options.dismissible !== false) {
        e.stopPropagation();
        if (options.onCancel) options.onCancel();
        closeModal();
        return;
      }
      if (e.key !== 'Tab') return;

      // 焦点圈在弹窗里
      const items = Array.from(box.querySelectorAll(FOCUSABLE)).filter((el) => el.offsetParent !== null);
      if (!items.length) return;
      const first = items[0];
      const last = items[items.length - 1];
      if (e.shiftKey && doc.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && doc.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    }

    doc.addEventListener('keydown', onKeydown, true);

    close.addEventListener('click', () => {
      if (options.onCancel) options.onCancel();
      closeModal();
    });
    cancel.addEventListener('click', () => {
      if (options.onCancel) options.onCancel();
      closeModal();
    });
    if (options.dismissible !== false) {
      mask.addEventListener('mousedown', (e) => {
        if (e.target === mask) closeModal();
      });
    }

    confirm.addEventListener('click', async () => {
      if (!options.onConfirm) return closeModal();
      confirm.classList.add('is-loading');
      confirm.disabled = true;
      try {
        const keep = await options.onConfirm();
        if (keep !== false) closeModal();
      } finally {
        confirm.classList.remove('is-loading');
        confirm.disabled = false;
      }
    });

    // 初始焦点：优先第一个可聚焦控件，否则确认键
    requestAnimationFrame(() => {
      const first = box.querySelector(FOCUSABLE);
      (first || confirm).focus();
    });

    return { close: closeModal, body, box };
  }

  /* ==========================================================================
     格式化
     ========================================================================== */
  const format = {
    /** 12.3 → "12.3"；12.0 → "12"；最多 3 位小数 */
    price(v) {
      const n = Number(v);
      if (!Number.isFinite(n)) return '—';
      if (n >= 100) return n.toFixed(2).replace(/\.?0+$/, '');
      return n.toFixed(3).replace(/0+$/, '').replace(/\.$/, '');
    },
    /** 千分位金额 */
    money(v, digits = 2) {
      const n = Number(v) || 0;
      return n.toLocaleString('zh-CN', { minimumFractionDigits: digits, maximumFractionDigits: digits });
    },
    /** 1000000 → "1M"；128000 → "128K" */
    ctx(n) {
      n = Number(n) || 0;
      if (n >= 1e6) return (n / 1e6).toFixed(n % 1e6 === 0 ? 0 : 2).replace(/\.?0+$/, '') + 'M';
      if (n >= 1e3) return (n / 1e3).toFixed(n % 1e3 === 0 ? 0 : 1).replace(/\.?0+$/, '') + 'K';
      return String(n);
    },
    /** 1536 → "1.5 KB" */
    bytes(n, digits = 1) {
      n = Number(n) || 0;
      const units = ['B', 'KB', 'MB', 'GB', 'TB'];
      let i = 0;
      while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
      return (i === 0 ? n : n.toFixed(digits)) + ' ' + units[i];
    },
    /** 相对时间：刚刚 / 3 分钟前 / 2 小时前 / 日期 */
    ago(ts) {
      const d = new Date(ts);
      const diff = (Date.now() - d.getTime()) / 1000;
      if (diff < 60) return '刚刚';
      if (diff < 3600) return Math.floor(diff / 60) + ' 分钟前';
      if (diff < 86400) return Math.floor(diff / 3600) + ' 小时前';
      if (diff < 86400 * 7) return Math.floor(diff / 86400) + ' 天前';
      return d.toLocaleDateString('zh-CN');
    }
  };

  /* ==========================================================================
     通用增量列表
     ========================================================================== */
  /**
   * 只更新变化的部分，顺序变化时做 FLIP 动画，并保持滚动位置。
   *
   * const ins = Folio.list(el, {
   *   gap: 10,
   *   key: item => item.id,
   *   fingerprint: item => `${item.price}`,
   *   create: item => HTMLElement,
   *   render: (item, el, i) => { ... }
   * });
   * ins.update(items);
   */
  function list(container, options) {
    const keyOf = options.key || ((item, i) => String(i));
    const fingerprintOf = options.fingerprint || ((item) => JSON.stringify(item));
    const render = options.render || (() => {});
    const create = options.create || (() => {
      const el = doc.createElement('div');
      el.className = 'f-card';
      return el;
    });
    const gap = options.gap;
    if (gap != null) container.style.gap = gap + 'px';

    const nodes = new Map();   // key -> element
    let orderKey = '';
    let contentKey = '';

    function buildFirst(items) {
      container.replaceChildren();
      nodes.clear();
      const frag = doc.createDocumentFragment();
      items.forEach((item, i) => {
        const el = create(item, i);
        el.dataset.fkey = String(keyOf(item, i));
        el.style.setProperty('--i', String(Math.min(i, 12)));
        el.classList.add('f-card--enter');
        render(item, el, i);
        nodes.set(el.dataset.fkey, el);
        frag.appendChild(el);
      });
      container.appendChild(frag);
    }

    function patch(items) {
      items.forEach((item, i) => {
        const el = nodes.get(String(keyOf(item, i)));
        if (el) render(item, el, i);
      });
    }

    function reorder(items) {
      const scrollTop = container.scrollTop;
      const firstRects = new Map();
      for (const [k, el] of nodes) {
        if (el.isConnected) firstRects.set(k, el.getBoundingClientRect());
      }

      const next = new Map();
      const frag = doc.createDocumentFragment();

      items.forEach((item, i) => {
        const k = String(keyOf(item, i));
        let el = nodes.get(k);
        if (!el) {
          el = create(item, i);
          el.dataset.fkey = k;
          el.classList.remove('f-card--enter');
          render(item, el, i);
        } else {
          render(item, el, i);
        }
        next.set(k, el);
        frag.appendChild(el);
      });

      nodes.clear();
      next.forEach((v, k) => nodes.set(k, v));

      container.replaceChildren(frag);
      container.scrollTop = scrollTop;

      // FLIP：只动位置发生变化的元素
      for (const [k, first] of firstRects) {
        const el = nodes.get(k);
        if (!el || !el.animate) continue;
        const last = el.getBoundingClientRect();
        const dx = first.left - last.left;
        const dy = first.top - last.top;
        if (Math.abs(dx) < 1 && Math.abs(dy) < 1) continue;

        el.animate(
          [{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'translate(0, 0)' }],
          { duration: 420, easing: 'cubic-bezier(.22,1,.36,1)' }
        );
      }
    }

    function update(items) {
      items = items || [];

      const nextOrder = items.map((item, i) => String(keyOf(item, i))).join('\u0001');
      const nextContent = nextOrder + '\u0002' +
        items.map((item) => String(fingerprintOf(item))).join('\u0001');

      if (nextContent === contentKey && nodes.size === items.length) return;

      if (nodes.size === 0) {
        buildFirst(items);
      } else if (nextOrder === orderKey) {
        patch(items);
      } else {
        reorder(items);
      }

      orderKey = nextOrder;
      contentKey = nextContent;
    }

    return {
      update,
      get size() { return nodes.size; },
      reset() {
        nodes.clear();
        orderKey = '';
        contentKey = '';
        container.replaceChildren();
      }
    };
  }

  /* ==========================================================================
     进度条
     ========================================================================== */
  const progress = {
    /** 设置单条进度，返回实际百分比 */
    set(el, value, max = 100) {
      if (!el) return 0;
      const pct = max > 0 ? Math.max(0, Math.min(100, (value / max) * 100)) : 0;
      el.style.setProperty('--f-progress-value', pct.toFixed(2) + '%');
      el.setAttribute('aria-valuenow', String(Math.round(pct)));
      return pct;
    },

    /** 设置某一段的起点与宽度（都是百分比） */
    segment(el, from, width) {
      if (!el) return;
      const f = Math.max(0, Number(from) || 0);
      const w = Math.max(0, Number(width) || 0);
      el.style.setProperty('--f-seg-from', f.toFixed(3) + '%');
      el.style.setProperty('--f-seg-w', w.toFixed(3) + '%');
    },

    /** 一次性设置多段，自动首尾相接 */
    segments(container, items) {
      if (!container) return;
      const segs = container.querySelectorAll('.f-progress__seg');
      let cursor = 0;
      Array.prototype.forEach.call(segs, (el, i) => {
        const item = (items && items[i]) || {};
        const w = Number(item.value) || 0;
        progress.segment(el, item.from == null ? cursor : item.from, w);
        cursor += w;
      });
    },

    /** 切换"不确定进度" */
    indeterminate(el, on = true) {
      if (el) el.classList.toggle('f-progress--indeterminate', !!on);
    }
  };

  /* ==========================================================================
     拖动条（无边框窗口）
     ========================================================================== */
  /**
   * @param {HTMLElement} el 拖动区
   * @param {Function} sender 自定义发送函数，默认走 WebView2
   */
  function bindDrag(el, sender) {
    if (!el) return;
    const send = sender || ((msg) => webview2 && webview2.postMessage(msg));

    el.addEventListener('mousedown', (e) => {
      if (e.button !== 0) return;
      send({ type: 'window.drag' });
    });
    // 双击标题栏最大化 / 还原
    el.addEventListener('dblclick', () => send({ type: 'window.toggleMaximize' }));
  }

  /* ==========================================================================
     折叠分区
     ========================================================================== */
  function bindCollapse(section) {
    if (!section) return;
    const head = section.querySelector('.f-section__head');
    if (!head || head.classList.contains('is-non-collapsible')) return;
    if (head.dataset.fCollapse === '1') return;
    head.dataset.fCollapse = '1';

    // 键盘可达
    head.setAttribute('role', 'button');
    head.setAttribute('tabindex', '0');
    head.setAttribute('aria-expanded', String(!section.classList.contains('is-collapsed')));

    const toggle = () => {
      const collapsed = section.classList.toggle('is-collapsed');
      head.setAttribute('aria-expanded', String(!collapsed));
    };

    head.addEventListener('click', toggle);
    head.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        toggle();
      }
    });
  }

  function initCollapse(scope = doc) {
    if (!scope || !scope.querySelectorAll) return;
    scope.querySelectorAll('.f-section').forEach(bindCollapse);
  }

  /* ==========================================================================
     浮层提示
     ========================================================================== */
  let tipEl = null;
  let tipTarget = null;

  function showTip(target) {
    const html = target.getAttribute('data-tip-html');
    const text = target.getAttribute('data-tip');
    if (!html && !text) return;

    hideTip();
    tipTarget = target;

    tipEl = doc.createElement('div');
    tipEl.className = 'f-tooltip';
    tipEl.setAttribute('role', 'tooltip');
    if (html) tipEl.innerHTML = html;
    else tipEl.textContent = text;
    doc.body.appendChild(tipEl);

    positionTip(target);
  }

  function positionTip(target) {
    if (!tipEl) return;
    const r = target.getBoundingClientRect();
    const tw = tipEl.offsetWidth;
    const th = tipEl.offsetHeight;
    const pad = 8;

    let top = r.bottom + pad;
    if (top + th > window.innerHeight - pad) top = Math.max(pad, r.top - th - pad);

    let left = r.left + r.width / 2 - tw / 2;
    left = Math.max(pad, Math.min(left, window.innerWidth - tw - pad));

    tipEl.style.top = top + 'px';
    tipEl.style.left = left + 'px';
  }

  function hideTip() {
    if (tipEl) { tipEl.remove(); tipEl = null; }
    tipTarget = null;
  }

  /** 给 [data-tip] / [data-tip-html] 元素接线（事件委托，动态元素也生效） */
  function initTooltip(scope = doc) {
    const node = scope === doc ? doc : scope;
    if (node.dataset && node.dataset.fTip === '1') return;
    if (node.dataset) node.dataset.fTip = '1';

    let timer = null;

    node.addEventListener('mouseover', (e) => {
      const t = e.target.closest && e.target.closest('[data-tip],[data-tip-html]');
      if (!t || t === tipTarget) return;
      clearTimeout(timer);
      timer = setTimeout(() => showTip(t), 120);
    });

    node.addEventListener('mouseout', (e) => {
      const t = e.target.closest && e.target.closest('[data-tip],[data-tip-html]');
      if (!t) return;
      clearTimeout(timer);
      hideTip();
    });

    node.addEventListener('focusin', (e) => {
      const t = e.target.closest && e.target.closest('[data-tip],[data-tip-html]');
      if (t) showTip(t);
    });
    node.addEventListener('focusout', hideTip);

    window.addEventListener('scroll', hideTip, true);
    window.addEventListener('resize', hideTip);
    doc.addEventListener('keydown', (e) => { if (e.key === 'Escape') hideTip(); });
  }

  /* ==========================================================================
     下拉菜单
     ========================================================================== */
  let openMenu = null;

  /**
   * Folio.menu(anchor, [
   *   { label: '编辑', onClick: fn },
   *   { sep: true },
   *   { label: '删除', danger: true, onClick: fn }
   * ])
   */
  function menu(anchor, items) {
    closeMenu();
    if (!anchor) return null;

    const el = doc.createElement('div');
    el.className = 'f-menu';
    el.setAttribute('role', 'menu');

    items.forEach((item) => {
      if (item.sep) {
        const sep = doc.createElement('div');
        sep.className = 'f-menu__sep';
        el.appendChild(sep);
        return;
      }
      const btn = doc.createElement('button');
      btn.type = 'button';
      btn.className = 'f-menu__item' + (item.danger ? ' is-danger' : '');
      btn.setAttribute('role', 'menuitem');
      btn.textContent = item.label;
      btn.addEventListener('click', () => {
        closeMenu();
        if (item.onClick) item.onClick();
      });
      el.appendChild(btn);
    });

    doc.body.appendChild(el);

    // 定位：默认贴左下方，空间不够就翻上去
    const r = anchor.getBoundingClientRect();
    const mw = el.offsetWidth;
    const mh = el.offsetHeight;
    let top = r.bottom + 6;
    if (top + mh > window.innerHeight - 8) top = Math.max(8, r.top - mh - 6);
    let left = Math.min(r.left, window.innerWidth - mw - 8);
    el.style.top = top + 'px';
    el.style.left = Math.max(8, left) + 'px';

    const first = el.querySelector('.f-menu__item');
    if (first) first.focus();

    // 键盘上下选择
    el.addEventListener('keydown', (e) => {
      const list = Array.from(el.querySelectorAll('.f-menu__item'));
      const i = list.indexOf(doc.activeElement);
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        list[(i + 1) % list.length].focus();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        list[(i - 1 + list.length) % list.length].focus();
      } else if (e.key === 'Escape') {
        closeMenu();
        anchor.focus();
      }
    });

    setTimeout(() => {
      doc.addEventListener('mousedown', onOutside);
      doc.addEventListener('keydown', onEsc);
    }, 0);

    function onOutside(e) {
      if (!el.contains(e.target)) closeMenu();
    }
    function onEsc(e) {
      if (e.key === 'Escape') { closeMenu(); anchor.focus(); }
    }

    openMenu = {
      el,
      close() {
        doc.removeEventListener('mousedown', onOutside);
        doc.removeEventListener('keydown', onEsc);
        el.remove();
        openMenu = null;
      }
    };

    return openMenu;
  }

  function closeMenu() {
    if (openMenu) openMenu.close();
  }

  /** 给 [data-menu] 元素接线：值为菜单项 id，配合 Folio.menus 注册表 */
  function initMenu(scope = doc) {
    if (!scope || !scope.querySelectorAll) return;
    scope.querySelectorAll('[data-menu]').forEach((btn) => {
      if (btn.dataset.fMenu === '1') return;
      btn.dataset.fMenu = '1';
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        const items = Folio.menus[btn.getAttribute('data-menu')];
        if (items) menu(btn, items);
      });
    });
  }

  /* ==========================================================================
     选项卡
     ========================================================================== */
  /** <div class="f-tabs"><button class="f-tabs__tab" data-tab="a">…</button></div>
   *  <div data-tab-panel="a">…</div> */
  function initTabs(scope = doc) {
    if (!scope || !scope.querySelectorAll) return;
    scope.querySelectorAll('.f-tabs').forEach((tabs) => {
      if (tabs.dataset.fTabs === '1') return;
      tabs.dataset.fTabs = '1';
      tabs.setAttribute('role', 'tablist');

      const btns = Array.from(tabs.querySelectorAll('.f-tabs__tab'));

      const activate = (btn) => {
        btns.forEach((b) => {
          const on = b === btn;
          b.classList.toggle('is-active', on);
          b.setAttribute('aria-selected', String(on));
          b.setAttribute('role', 'tab');
          const panel = doc.querySelector('[data-tab-panel="' + b.dataset.tab + '"]');
          if (panel) panel.hidden = !on;
        });
      };

      btns.forEach((b) => {
        b.addEventListener('click', () => activate(b));
        b.addEventListener('keydown', (e) => {
          const i = btns.indexOf(b);
          if (e.key === 'ArrowRight') { e.preventDefault(); btns[(i + 1) % btns.length].focus(); }
          if (e.key === 'ArrowLeft') { e.preventDefault(); btns[(i - 1 + btns.length) % btns.length].focus(); }
        });
      });

      const initial = btns.find((b) => b.classList.contains('is-active')) || btns[0];
      if (initial) activate(initial);
    });
  }

  /* ==========================================================================
     复制
     ========================================================================== */
  async function copy(text) {
    try {
      if (navigator.clipboard && window.isSecureContext) {
        await navigator.clipboard.writeText(text);
        return true;
      }
    } catch { /* 落到下面的兜底 */ }

    const ta = doc.createElement('textarea');
    ta.value = text;
    ta.setAttribute('readonly', '');
    ta.style.cssText = 'position:fixed;top:-1000px;opacity:0';
    doc.body.appendChild(ta);
    ta.select();
    let ok = false;
    try { ok = doc.execCommand('copy'); } catch { ok = false; }
    ta.remove();
    return ok;
  }

  /* ==========================================================================
     统一接线
     ========================================================================== */
  /** 一次性初始化页内所有声明式组件；可用 { brand:false, density:false } 跳过恢复 */
  function init(scope = doc, options = {}) {
    if (scope && !scope.nodeType) {
      options = scope;
      scope = doc;
    }
    const opts = options || {};
    if (opts.brand !== false) brand.init();
    if (opts.density !== false) density.init();
    initTooltip(scope);
    initCollapse(scope);
    initTabs(scope);
    initMenu(scope);
  }

  /* ==========================================================================
     导出
     ========================================================================== */
  const Folio = {
    rpc,
    toast,
    modal,
    format,
    list,
    progress,
    theme,
    brand,
    density,
    bindDrag,
    bindCollapse,
    initCollapse,
    initTooltip,
    initTabs,
    initMenu,
    menu,
    closeMenu,
    copy,
    init,
    /** 自定义传输层：async (type, data) => result */
    transport: null,
    /** [data-menu] 用的菜单项注册表 */
    menus: {},
    _stateListeners: [],
    _eventListeners: [],
    onState(fn) { Folio._stateListeners.push(fn); },
    onEvent(fn) { Folio._eventListeners.push(fn); },
    get host() { return webview2 ? 'webview2' : 'browser'; }
  };

  window.Folio = Folio;
})();
