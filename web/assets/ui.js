/* Shared UI helpers: escaping, formatting, icons, toasts and dialogs. */

const ICONS = {
  discover:
    '<circle cx="12" cy="12" r="9"/><path d="m15.7 8.3-2.2 5.2-5.2 2.2 2.2-5.2 5.2-2.2Z"/>',
  download:
    '<path d="M12 3v11"/><path d="m7.5 10 4.5 4.5L16.5 10"/><path d="M4 19.5h16"/>',
  library:
    '<path d="m12 2.8 8.2 4.6v9.2L12 21.2l-8.2-4.6V7.4L12 2.8Z"/><path d="m3.8 7.4 8.2 4.6 8.2-4.6"/><path d="M12 12v9.2"/>',
  globe:
    '<circle cx="12" cy="12" r="9"/><path d="M3 12h18"/><path d="M12 3c2.6 2.6 4 5.6 4 9s-1.4 6.4-4 9c-2.6-2.6-4-5.6-4-9s1.4-6.4 4-9Z"/>',
  settings:
    '<path d="M4 7h9"/><path d="M17 7h3"/><circle cx="15" cy="7" r="2"/><path d="M4 17h3"/><path d="M11 17h9"/><circle cx="9" cy="17" r="2"/>',
  refresh:
    '<path d="M20 11a8 8 0 0 0-14.3-4.2L4 8.5"/><path d="M4 4v4.5h4.5"/><path d="M4 13a8 8 0 0 0 14.3 4.2L20 15.5"/><path d="M20 20v-4.5h-4.5"/>',
  search: '<circle cx="11" cy="11" r="6.8"/><path d="m20 20-3.4-3.4"/>',
  close: '<path d="m6 6 12 12M18 6 6 18"/>',
  arrowRight: '<path d="M4.5 12h15"/><path d="m13.5 6 6 6-6 6"/>',
  arrowDown: '<path d="M12 4v15"/><path d="m6 13 6 6 6-6"/>',
  check: '<path d="m5 12.5 4.5 4.5L19 7.5"/>',
  alert:
    '<path d="M12 4 3 20h18L12 4Z"/><path d="M12 10v4.2"/><circle cx="12" cy="17" r=".7" fill="currentColor"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v5.2"/><circle cx="12" cy="8" r=".7" fill="currentColor"/>',
  folder:
    '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z"/>',
  trash:
    '<path d="M4 7h16"/><path d="M9 7V4h6v3"/><path d="M6.5 7 7.5 20h9L17.5 7"/><path d="M10 11v5M14 11v5"/>',
  external:
    '<path d="M14 4h6v6"/><path d="m20 4-9.7 9.7"/><path d="M18 13.5V18a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4.5"/>',
  cube: '<path d="m12 2.8 8.2 4.6v9.2L12 21.2l-8.2-4.6V7.4L12 2.8Z"/><path d="m3.8 7.4 8.2 4.6 8.2-4.6"/><path d="M12 12v9.2"/>',
  texture:
    '<rect x="3.5" y="3.5" width="17" height="17" rx="3"/><path d="m4.5 16 4.6-4.6 3.2 3.2 2.7-2.7 4.5 4.5"/><circle cx="9" cy="8.5" r="1.4"/>',
  sparkles:
    '<path d="m12 3 1.6 4.4L18 9l-4.4 1.6L12 15l-1.6-4.4L6 9l4.4-1.6L12 3Z"/><path d="m18.5 14 .8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8.8-2.2Z"/>',
  rotate:
    '<path d="M20 11a8 8 0 0 0-14.3-4.2L4 8.5"/><path d="M4 4v4.5h4.5"/><path d="M4 13a8 8 0 0 0 14.3 4.2L20 15.5"/><path d="M20 20v-4.5h-4.5"/>',
  wire:
    '<path d="m12 3 8 14H4L12 3Z"/><path d="M12 3v14"/><path d="M8 17 12 10l4 7"/>',
  target:
    '<circle cx="12" cy="12" r="7.5"/><circle cx="12" cy="12" r="2.2"/><path d="M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3"/>',
  play: '<path d="M7 4.5 19 12 7 19.5v-15Z"/>',
  pause: '<path d="M8 5v14M16 5v14"/>',
  chevronRight: '<path d="m9 5 7 7-7 7"/>',
  arrowUpRight: '<path d="M7 17 17 7"/><path d="M8 7h9v9"/>',
  shield:
    '<path d="M12 3 5 6v5.5c0 4.3 2.9 7.6 7 9.5 4.1-1.9 7-5.2 7-9.5V6l-7-3Z"/><path d="m9 12 2.2 2.2L15.4 10"/>',
  plug:
    '<path d="M9 3v5M15 3v5"/><path d="M6 8h12v3.5a6 6 0 0 1-6 6 6 6 0 0 1-6-6V8Z"/><path d="M12 17.5V21"/>',
  cpu: '<rect x="6.5" y="6.5" width="11" height="11" rx="2"/><path d="M9.5 3v3.5M14.5 3v3.5M9.5 17.5V21M14.5 17.5V21M3 9.5h3.5M3 14.5h3.5M17.5 9.5H21M17.5 14.5H21"/>',
  image:
    '<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><circle cx="8.5" cy="9.5" r="1.6"/><path d="m4.5 17 4.8-4.8 3.3 3.3 2.8-2.8 4.6 4.6"/>',
  clock: '<circle cx="12" cy="12" r="9"/><path d="M12 7v5.4l3.4 2"/>',
  key: '<circle cx="8" cy="15.5" r="3.8"/><path d="m10.8 12.8 8.4-8.4"/><path d="m16 7.6 2.4 2.4"/><path d="m13.4 10.2 2 2"/>',
  heart: '<path d="M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10Z"/>',
  eye: '<path d="M2.5 12S6 5.8 12 5.8 21.5 12 21.5 12 18 18.2 12 18.2 2.5 12 2.5 12Z"/><circle cx="12" cy="12" r="2.8"/>',
  archive:
    '<rect x="3.5" y="4.5" width="17" height="5" rx="1.5"/><path d="M5 9.5V19a1.5 1.5 0 0 0 1.5 1.5h11A1.5 1.5 0 0 0 19 19V9.5"/><path d="M10 13.5h4"/>',
  move: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z"/><path d="M9.5 13h7"/><path d="m14 10.5 2.5 2.5-2.5 2.5"/>',
  upload: '<path d="M12 16V5"/><path d="m7.5 9.5 4.5-4.5 4.5 4.5"/><path d="M4 19.5h16"/>',
  copy: '<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 0 1 2-2h9"/>',
  terminal: '<path d="m5 7 5 5-5 5"/><path d="M12 17h7"/>',
};

export function icon(name, size = 18, cls = '') {
  const body = ICONS[name] || ICONS.info;
  return `<svg class="icon ${cls}" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${body}</svg>`;
}

export function esc(value = '') {
  return String(value ?? '').replace(/[&<>"']/g, (c) => {
    switch (c) {
      case '&': return '&amp;';
      case '<': return '&lt;';
      case '>': return '&gt;';
      case '"': return '&quot;';
      case "'": return '&#39;';
      default: return c;
    }
  });
}

export function clamp(value, min, max) {
  return Math.min(max, Math.max(min, value));
}

export function formatBytes(bytes, forceDigits = null) {
  const value = Number(bytes);
  if (!Number.isFinite(value) || value <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const index = Math.min(units.length - 1, Math.floor(Math.log(value) / Math.log(1024)));
  const scaled = value / 1024 ** index;
  const digits = forceDigits ?? (index === 0 ? 0 : scaled >= 100 ? 0 : scaled >= 10 ? 1 : 2);
  return `${scaled.toFixed(digits)} ${units[index]}`;
}

export function formatSpeed(bytesPerSecond) {
  if (!bytesPerSecond || bytesPerSecond <= 0) return '—';
  return `${formatBytes(bytesPerSecond)}/s`;
}

export function formatNumber(count) {
  const n = Number(count) || 0;
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1).replace(/\.0$/, '')}M`;
  if (n >= 10_000) return `${(n / 1000).toFixed(1).replace(/\.0$/, '')}k`;
  if (n >= 1000) return `${(n / 1000).toFixed(1).replace(/\.0$/, '')}k`;
  return String(n);
}

export function formatInt(count) {
  return new Intl.NumberFormat('zh-CN').format(Number(count) || 0);
}

export function pad2(n) {
  return String(n).padStart(2, '0');
}

export function formatDate(unix) {
  if (!unix) return '—';
  const d = new Date(unix * 1000);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

export function timeAgo(unix) {
  if (!unix) return '—';
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - unix);
  if (diff < 45) return '刚刚';
  if (diff < 3600) return `${Math.max(1, Math.floor(diff / 60))} 分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`;
  if (diff < 86400 * 30) return `${Math.floor(diff / 86400)} 天前`;
  return formatDate(unix).slice(0, 10);
}

export function extOf(path = '') {
  const name = String(path).split('/').pop() || '';
  const idx = name.lastIndexOf('.');
  return idx >= 0 ? name.slice(idx + 1).toLowerCase() : '';
}

export function fileBaseName(path = '') {
  return String(path).split('/').pop() || path;
}

export function kindLabel(kind) {
  return kind === 'model' ? '3D 模型' : 'PBR 贴图';
}

export function kindShort(kind) {
  return kind === 'model' ? '模型' : '贴图';
}

export function formatResolutionLabel(res = '') {
  const key = String(res).toLowerCase();
  if (key === 'source') return '原始文件';
  return key.toUpperCase();
}

const CATEGORY_ZH = {
  wood: '木材', metal: '金属', rock: '岩石', stone: '石材', brick: '砖石', concrete: '混凝土',
  plaster: '灰泥', tiles: '瓷砖', floor: '地板', ground: '地面', road: '道路', asphalt: '沥青',
  wall: '墙面', ceiling: '天花板', roof: '屋顶', fabric: '织物', leather: '皮革', plastic: '塑料',
  paper: '纸张', organic: '有机物', nature: '自然', outdoor: '户外', indoor: '室内',
  furniture: '家具', seating: '座椅', decor: '装饰', lighting: '灯具', lamp: '灯具', plant: '植物',
  plants: '植物', food: '食物', liquid: '液体', snow: '雪地', ice: '冰', sand: '沙地', grass: '草地',
  dirt: '泥土', forest: '森林', bark: '树皮', marble: '大理石', granite: '花岗岩', ceramic: '陶瓷',
  glass: '玻璃', rubber: '橡胶', carpet: '地毯', book: '书籍', books: '书籍', electronics: '电子',
  industrial: '工业', container: '容器', containers: '容器', tool: '工具', tools: '工具', toy: '玩具',
  toys: '玩具', vehicle: '载具', architecture: '建筑', props: '道具', prop: '道具', sculpt: '雕刻',
  statue: '雕像', character: '角色', chair: '椅子', table: '桌子', tables: '桌子', shelf: '置物架',
  cabinet: '柜子', door: '门', window: '窗', stairs: '楼梯', column: '柱', barrel: '木桶', crate: '木箱',
  box: '盒子', boulder: '巨石', cliff: '悬崖', terrain: '地形', aerial: '航拍', 'man made': '人造',
  man_made: '人造', manmade: '人造', weathered: '风化', worn: '磨损', cracked: '开裂', vintage: '复古',
  modern: '现代', old: '旧物', clean: '洁净', rough: '粗糙', smooth: '光滑', patterned: '图案',
  large: '大型', small: '小型', medium: '中型', round: '圆形', square: '方形', dark: '深色',
  light: '浅色', colorful: '彩色', brown: '棕色', gray: '灰色', grey: '灰色', white: '白色',
  black: '黑色', red: '红色', green: '绿色', blue: '蓝色', yellow: '黄色', orange: '橙色',
  pink: '粉色', gold: '金色', rustic: '乡村', medieval: '中世纪', gothic: '哥特', victorian: '维多利亚',
  'sci-fi': '科幻', sci_fi: '科幻', fantasy: '奇幻', 'low-poly': '低模', low_poly: '低模',
  'game ready': '游戏就绪', 'high detail': '高细节', nature: '自然', ground: '地面', roads: '道路',
  concrete: '混凝土', pavement: '路面', paving: '铺装', gravel: '砾石', mud: '泥地', moss: '苔藓',
  leaves: '落叶', bark: '树皮', bamboo: '竹', wicker: '藤编', rattan: '藤编', velvet: '丝绒',
  canvas: '帆布', denim: '牛仔布', knit: '针织', wool: '羊毛', cotton: '棉布', linen: '亚麻',
  porcelain: '瓷器', copper: '铜', brass: '黄铜', bronze: '青铜', iron: '铁', steel: '钢',
  aluminum: '铝', chrome: '铬', rusty: '生锈', rust: '锈蚀', painted: '涂漆', polished: '抛光',
  brushed: '拉丝', damask: '提花', herringbone: '人字拼', plank: '木板', planks: '木板',
  parquet: '拼花地板', cobble: '鹅卵石', cobblestone: '鹅卵石', slate: '板岩', sandstone: '砂岩',
  limestone: '石灰岩', cliff: '悬崖', mountain: '山岩', path: '小径', garden: '花园', tree: '树',
  trees: '树', bush: '灌木', flower: '花', flowers: '花', coral: '珊瑚', underwater: '水下',
  kitchen: '厨房', bathroom: '浴室', bedroom: '卧室', living: '客厅', office: '办公室',
  bar: '酒吧', restaurant: '餐厅', shop: '商店', warehouse: '仓库', factory: '工厂',
  medieval: '中世纪', fantasy: '奇幻', 'sci-fi': '科幻', futuristic: '未来感', ancient: '古老',
  broken: '破损', damaged: '损坏', dirty: '脏污', dusty: '积灰', wet: '潮湿', dry: '干燥',
  cracked: '开裂', seamless: '无缝', tileable: '可平铺', square: '方形', rectangle: '长方形',
  round: '圆形', tall: '高', short: '矮', wide: '宽', thin: '薄', heavy: '厚重',
  natural: '自然', 'raw wood': '原木', 'plaster-concrete': '灰泥混凝土', rocks: '岩石',
  'ground cover': '地被植物', structures: '建筑结构', roofing: '屋面', appliances: '家电',
  shelves: '置物架', rigged: '已绑定骨骼', buildings: '建筑', dishes: '餐具',
  'wall decoration': '墙面装饰', vases: '花瓶', 'potted plants': '盆栽', stretchy: '弹性面料',
  instrument: '乐器', ships: '船只', fleece: '抓绒', bed: '床', hessian: '麻布',
  weapons: '武器', fur: '毛皮', crepe: '绉纱', firearms: '枪械', jacquard: '提花',
  woven: '编织', creature: '生物', corduroy: '灯芯绒', suede: '绒面革',
  succulent: '多肉植物', satin: '缎面', decorative: '装饰', 'collection: project_lighthouse': '合集 · 灯塔项目',
  'collection: the_shed': '合集 · 工具棚', 'collection: hidden_alley': '合集 · 隐秘小巷',
  'collection: smugglers_cove': '合集 · 走私者海湾', 'collection: namaqualand': '合集 · 纳马夸兰',
  'collection: verdant_trail': '合集 · 翠绿小径', 'collection: moon': '合集 · 月球',
  'collection: pine_forest': '合集 · 松树林',
  material: '材质', decal: '贴花', atlas: '图集', '3d-model': '3D 模型', substance: '智能材质',
  'food & drink': '食物与饮品', clutter: '杂物', weapons: '武器', transport: '交通工具',
  'furniture & decor': '家具与装饰', objects: '物品', nature: '自然', animals: '动物',
  buildings: '建筑', 'people & characters': '人物与角色', 'scenes & levels': '场景与关卡', other: '其他',
  'characters-creatures': '角色与生物', 'animals-pets': '动物与宠物', 'cars-vehicles': '汽车与载具',
  'food-drink': '食物与饮品', 'furniture-home': '家具与家居', 'nature-plants': '自然与植物',
  'science-technology': '科技', 'weapons-military': '武器与军事', 'art-abstract': '艺术与抽象',
  'fashion-style': '时尚', 'places-scenes': '场景', 'sports-outdoors': '运动与户外',
  'architecture': '建筑', 'electronics': '电子', 'misc': '其他',
  apple: '苹果', fruit: '水果', sign: '标识', traffic: '交通', lowpoly: '低模', low_poly: '低模',
  "low poly": '低模', 'game-ready': '游戏就绪', 'game ready': '游戏就绪', pbr: 'PBR',
  ceramic: '陶瓷', porcelain: '瓷器', organic: '有机物', food: '食物', '3d': '3D',
  'stylized': '风格化', stylized: '风格化', cartoon: '卡通', realistic: '写实',
};

export function categoryLabel(raw = '') {
  const key = String(raw).toLowerCase();
  if (CATEGORY_ZH[key]) return CATEGORY_ZH[key];
  if (key.startsWith('collection:')) {
    const name = key.slice('collection:'.length).trim().replace(/[_-]+/g, ' ');
    return `合集 · ${name.replace(/\b[a-z]/g, (c) => c.toUpperCase())}`;
  }
  return key.replace(/[_-]+/g, ' ');
}

export function categorySubtitle(categories = [], limit = 2) {
  const seen = new Set();
  const labels = [];
  for (const raw of categories) {
    const label = categoryLabel(raw);
    if (!seen.has(label)) {
      seen.add(label);
      labels.push(label);
    }
    if (labels.length >= limit) break;
  }
  return labels.length ? labels.join(' · ') : '未分类';
}

export function kindBadge(kind) {
  return kind === 'model' ? '模型' : '贴图';
}

/* ---------- Toasts ---------- */

export function toast(message, type = 'info', timeout = 3800) {
  const root = document.getElementById('toast-root');
  if (!root) return;
  const el = document.createElement('div');
  el.className = `toast toast-${type}`;
  const iconName = type === 'success' ? 'check' : type === 'error' ? 'alert' : 'info';
  el.innerHTML = `<span class="toast-icon">${icon(iconName, 17)}</span><span class="toast-text">${esc(message)}</span>`;
  root.appendChild(el);
  const remove = () => {
    el.classList.add('toast-out');
    setTimeout(() => el.remove(), 220);
  };
  const timer = setTimeout(remove, timeout);
  el.addEventListener('click', () => {
    clearTimeout(timer);
    remove();
  });
}

/* ---------- Modal / confirm dialog ---------- */

let modalKeyHandler = null;

export function closeModal() {
  const root = document.getElementById('modal-root');
  if (!root) return;
  root.innerHTML = '';
  document.body.classList.remove('modal-open');
  if (modalKeyHandler) {
    document.removeEventListener('keydown', modalKeyHandler, true);
    modalKeyHandler = null;
  }
}

export function isModalOpen() {
  return Boolean(document.querySelector('#modal-root .modal-overlay'));
}

/**
 * actions: [{ label, kind = 'ghost', iconName, onClick?: async (close) => boolean|void, autofocus?, id? }]
 * If onClick returns false, the modal stays open; otherwise it closes after resolution.
 */
export function openModal({ title, body, actions = [], className = '', dismissible = true }) {
  const root = document.getElementById('modal-root');
  if (!root) return;
  closeModal();

  const wrap = document.createElement('div');
  wrap.className = 'modal-overlay';
  wrap.innerHTML = `
    <div class="modal ${className}" role="dialog" aria-modal="true" aria-label="${esc(title)}" tabindex="-1">
      <div class="modal-head">
        <h3>${esc(title)}</h3>
        <button class="icon-btn modal-close" type="button" aria-label="关闭">${icon('close', 18)}</button>
      </div>
      <div class="modal-body">${body}</div>
      ${actions.length ? '<div class="modal-foot"></div>' : ''}
    </div>`;

  const modal = wrap.querySelector('.modal');
  const foot = wrap.querySelector('.modal-foot');
  const close = () => closeModal();

  wrap.addEventListener('mousedown', (event) => {
    if (event.target === wrap && dismissible) close();
  });
  wrap.querySelector('.modal-close').addEventListener('click', close);

  let firstFocus = null;
  actions.forEach((action) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = `btn ${action.kind || 'ghost'}`;
    if (action.id) btn.id = action.id;
    btn.innerHTML = `${action.iconName ? icon(action.iconName, 16) : ''}<span>${esc(action.label)}</span>`;
    btn.addEventListener('click', async () => {
      if (btn.disabled) return;
      if (!action.onClick) {
        close();
        return;
      }
      btn.disabled = true;
      btn.classList.add('is-loading');
      try {
        const result = await action.onClick(close);
        if (result !== false) close();
      } catch (err) {
        toast(err?.message || '操作失败', 'error');
        btn.disabled = false;
        btn.classList.remove('is-loading');
      }
    });
    if (action.autofocus) firstFocus = btn;
    foot.appendChild(btn);
  });

  root.appendChild(wrap);
  document.body.classList.add('modal-open');

  modalKeyHandler = (event) => {
    if (event.key === 'Escape' && dismissible) {
      event.stopPropagation();
      close();
    }
  };
  document.addEventListener('keydown', modalKeyHandler, true);

  (firstFocus || modal).focus({ preventScroll: true });
}

export function confirmDialog({
  title,
  body,
  confirmLabel = '确认',
  cancelLabel = '取消',
  danger = false,
  onConfirm,
}) {
  openModal({
    title,
    body,
    actions: [
      { label: cancelLabel, kind: 'ghost' },
      {
        label: confirmLabel,
        kind: danger ? 'danger' : 'primary',
        autofocus: true,
        onClick: async () => {
          await onConfirm?.();
        },
      },
    ],
  });
}

export function debounce(fn, wait = 240) {
  let timer = null;
  return (...args) => {
    clearTimeout(timer);
    timer = setTimeout(() => fn(...args), wait);
  };
}