export type ShopMode = 'server' | 'browser';
export type DiscoveryMode = 'none' | 'sitemap' | 'search';

export type ReadingRule = { css: string; attr?: string | null } | { script: string; pointer: string };
export type RuleField = 'name' | 'price' | 'currency' | 'availability' | 'region' | 'platform' | 'product_id';

export interface ShopConfig {
  name: string;
  example_url: string;
  mode: ShopMode;
  browser_user_agent?: boolean;
  link_pattern: string;
  discovery: DiscoveryMode;
  sitemap_url?: string | null;
  search_url?: string | null;
  purchase_country: string;
  rules: Partial<Record<RuleField, ReadingRule | null>>;
}

export interface CustomShop extends ShopConfig {
  id: string;
  host: string;
  assignments: number;
}

export interface CapturePayload {
  url: string;
  html: string;
}

export interface ProductPreview {
  id: string;
  name: string;
  title: string;
  price_cents: number | null;
  availability: 'in_stock' | 'sold_out' | 'unknown';
  region: string | null;
  allowed: string[];
  platform_ids: number[];
  platform_unknown: boolean;
  key_game: boolean;
  addon: boolean;
  field_sources: Record<string, string>;
}

export interface ShopTestResult {
  product: ProductPreview;
  test_token: string;
}

export interface CaptureResult {
  product: ProductPreview;
  stored: { wish_id: string; game: string }[];
  needs_wish: boolean;
}

export const SHOP_HTML_LIMIT = 4 * 1024 * 1024;

export function productLinkPattern(raw: string): string {
  try {
    const url = new URL(raw);
    if (url.protocol !== 'https:' || url.pathname === '/') return '';
    return url.pathname.replace(/[^/]+(?=\/?$)/, '*');
  } catch {
    return '';
  }
}

export function readCaptureMessage(origin: string, value: unknown): CapturePayload | null {
  if (!value || typeof value !== 'object') return null;
  const { type, url, html } = value as Record<string, unknown>;
  if (type !== 'keyhunter-capture' || typeof url !== 'string' || typeof html !== 'string') return null;
  try {
    const product = new URL(url);
    if (product.protocol !== 'https:' || product.origin !== origin || new TextEncoder().encode(html).length > SHOP_HTML_LIMIT) return null;
    return { url, html };
  } catch {
    return null;
  }
}

export function captureBookmarklet(origin: string): string {
  const target = JSON.stringify(new URL(origin).origin);
  return [
    'javascript:(()=>{',
    'const origin=' + target + ';',
    'const bytes=new TextEncoder().encode(document.documentElement.outerHTML);',
    'const html=new TextDecoder().decode(bytes.subarray(0,' + SHOP_HTML_LIMIT + '),{stream:true});',
    "const payload={type:'keyhunter-capture',url:location.href,html};",
    "const popup=window.open(origin+'/?view=capture','keyhunter-capture','width=560,height=720');",
    'const copy=async()=>{try{',
    'await navigator.clipboard.writeText(JSON.stringify(payload));',
    "alert('Kopiert – füge es im KeyHunter-Fenster ein.');",
    "}catch{alert('Speichere die HTML-Seite und lade sie in KeyHunter hoch.');}};",
    'if(!popup){void copy();return;}',
    'const ready=event=>{',
    "if(event.origin!==origin||event.source!==popup||event.data?.type!=='keyhunter-ready')return;",
    "clearTimeout(timeout);window.removeEventListener('message',ready);popup.postMessage(payload,origin);",
    '};',
    "const timeout=setTimeout(()=>{window.removeEventListener('message',ready);void copy();},1800);",
    "window.addEventListener('message',ready);",
    '})()',
  ].join('');
}
