export interface SourceSettings {
  id: string;
  name?: string;
  mode?: 'server' | 'browser';
  kind: 'shop' | 'catalog';
  enabled: boolean;
  fee_estimation_enabled: boolean;
  fee_basis_points: number;
  configured: boolean;
  poll_interval_seconds: number;
  /**
   * Most fetches per day for this shop (effective value, 20 to 2000; null for IGDB).
   * PUT replaces it: null clears the setting, so the default applies again.
   */
  daily_jobs: number | null;
  /** The default of `daily_jobs` (environment variable or 500), shown as placeholder; null for IGDB. */
  daily_jobs_default: number | null;
  /** Fixed fee per order in cents (1.6.0), part of the fee estimate; null: none. PUT without it keeps it. */
  order_fee_cents?: number | null;
}
export interface Settings {
  target_country: string | null;
  currency: string;
  /** Order of the wishlist table columns (keys of `WISHLIST_COLUMNS`); the server returns a complete order. */
  wishlist_columns?: string[];
  /** Hidden wishlist columns and what opens the game page ("button", "title", "cover"), 0.7.1. */
  wishlist_hidden?: string[];
  wishlist_open?: string;
  /** Price-change arrows (1.1.3): "price" follows the price (green down = cheaper), "rating" says better or worse (green up). */
  trend_arrows?: 'price' | 'rating';
  /** "Ersparnis" also shows in red how much more the cheapest offer with VPN costs when the target country is cheapest (1.3.1). */
  vpn_surcharge?: boolean;
  /** Other editions of a wish are prepared, fetched and compared: the tab "Editionen" (1.5.2, on unless switched off). */
  editions_enabled?: boolean;
  /** Order and hidden columns of the offers table on the game page (0.8.2). */
  offers_columns: string[];
  offers_hidden: string[];
  sources: SourceSettings[];
  countries: string[];
  confirmed_activation_countries?: string[];
}
export class HttpError extends Error {
  status: number;
  constructor(
    status: number,
    message: string,
    public code?: string,
  ) {
    super(message);
    this.status = status;
  }
}
export interface CatalogGame {
  igdb_id: number;
  name: string;
  slug: string | null;
  summary: string | null;
  first_release_date: number | null;
  platforms: { id: number; name: string }[];
  aliases: string[];
  cover_url: string | null;
  artwork_url?: string | null;
  store_product_id?: string | null;
  version_parent: number | null;
  edition_name: string | null;
  kind: string;
  fetched_at: number;
}
/** Facts of the tab "Info" (1.6.0), from `GET /catalog/games/{id}` only; what IGDB does not know is null or empty. */
export interface GameInfo {
  critics: { score: number; count: number } | null;
  users: { score: number; count: number } | null;
  genres: string[];
  themes: string[];
  modes: string[];
  developers: string[];
  publishers: string[];
  age_ratings: string[];
  series: string[];
  links: { kind: string; url: string }[];
}
/** Current Xbox Store price in the target country (1.5.0). */
export interface StorePrice {
  cents: number;
  list_cents: number | null;
  until: number | null;
  observed_at: number;
  stale: boolean;
}
export interface PriceBadgeData {
  store?: StorePrice | null;
  cents: number | null;
  state: 'price' | 'unknown' | 'no_offer' | 'review' | 'error';
  observed_at: number | null;
  checked_at: number | null;
  stale: boolean;
  /** A job of the wish runs or waits for its shop (scheduler rule); shows "Wird gesucht …". */
  pending: boolean;
  /** A pending fetch the owner triggered (refresh, first search of a new wish): only then the page polls every 3 s. */
  refreshing?: boolean;
  /** Cheapest current offer of any region (valid in the target country or not). */
  world?: WorldBest | null;
  /** Cheapest current offer that needs a VPN, i.e. is not valid in the target country (1.3.1). */
  vpn_cents?: number | null;
  /**
   * Best price valid in the target country at the end of each of the last 14 UTC days (cents, oldest → newest, today = now);
   * null for a day without a valid price.
   */
  trend: (number | null)[];
  /** Last change of `cents` in the trend window (1.1.2); null without an earlier price to compare. */
  change?: PriceChange | null;
  /** Shop and region of the target-country price, when the server reports them . */
  source?: string | null;
  region?: string | null;
  /** Estimated total (shop fee from the settings) of the offer behind `cents`; null while that shop has no fee estimate (0.7.3). */
  estimate_cents?: number | null;
  /** The same prices compared by estimated totals; shops without a fee estimate do not count (0.7.3). */
  with_fees?: FeeView;
}
/** Cheapest current offer of any region. `cents` is the compared amount (base price, or estimated total in `with_fees`). */
interface WorldBest {
  cents: number;
  source?: string;
  region: string | null;
  observed_at: number | null;
  base_cents?: number;
  estimate_cents?: number | null;
  /** The region can be bought for the target country: activation confirmed there and the same market (0.9.3, RESP-14). */
  fits_target: boolean;
  /** Activation of the offer in the target country. */
  activation: 'confirmed' | 'blocked' | 'unknown';
  /** Last change of the cheapest price of any region (1.1.2). */
  change?: PriceChange | null;
}
interface FeeView {
  cents: number | null;
  /** Base price of the offer behind `cents`. */
  base_cents: number | null;
  observed_at: number | null;
  stale: boolean;
  source: string | null;
  region: string | null;
  world: WorldBest | null;
  vpn_cents?: number | null;
  trend: (number | null)[];
  change?: PriceChange | null;
}
/**
 * The last change of a best price (1.1.2): the price before it and when it happened; `changed_at` null when the price stayed
 * the same over the 14 days of the trend (`previous_cents` is then the price itself).
 */
export interface PriceChange {
  previous_cents: number;
  changed_at: number | null;
}
/** GET and POST /wishlist/{id}/editions: the wish and its tracked editions, and the state of their preparation. */
export interface EditionsView {
  items: WishlistItem[];
  preparing: boolean;
  error: string | null;
}
export interface WishlistItem {
  price_badge?: PriceBadgeData;
  id: string;
  game_id: string;
  platform_id: number;
  created_at: number;
  verification: 'catalog' | 'needs_review' | 'manual_unverified';
  game: CatalogGame | null;
  manual_title: string | null;
  /** In the shopping cart (0.8.0). */
  in_cart: boolean;
  /** Paused on its own (0.9.0): no automatic checks until `paused_until` (null: until resumed by hand). */
  paused?: boolean;
  paused_until?: number | null;
  /** Check priority (1.3.0): every interval three (`low`) or eight (`lowest`) times as long. */
  priority?: Priority;
  /** Own tags (1.3.0), by name. */
  tags?: TagRef[];
  /** Offers of the confirmed products (0.9.1, the count of the tab Angebote) and mappings waiting for a review. */
  offer_count?: number;
  review_count?: number;
}
export type Priority = 'normal' | 'low' | 'lowest';
/** Colours of the tag palette (`--tag-*` in styles/tokens.css). */
export const TAG_COLORS = ['blue', 'teal', 'green', 'yellow', 'orange', 'pink', 'purple', 'grey'] as const;
export type TagColor = (typeof TAG_COLORS)[number];
export interface TagRef {
  id: number;
  name: string;
  color: TagColor;
}
/** GET /tags: every tag with the number of wishes that carry it. */
export interface Tag extends TagRef {
  count: number;
}
export interface LibraryItem extends WishlistItem {
  acquired_at: number;
}
export type SourceStatuses = Record<string, { state: string; enabled: boolean; configured?: boolean; last_success_at: number | null; retry_at: number | null }>;
/** CSRF token of the signed-in session; empty while signed out. Every request that changes something sends it. */
let csrfToken = '';
export function setCsrf(token: string) {
  csrfToken = token;
}
const sessionEndListeners = new Set<(error: HttpError) => void>();
/**
 * Calls `listener` when a request of a signed-in session answers 401: the session ended (expired, signed out elsewhere).
 * The shell shows the sign-in; the token is gone by then, so a burst of 401s reports once. Returns the unsubscribe.
 */
export function onSessionEnd(listener: (error: HttpError) => void): () => void {
  sessionEndListeners.add(listener);
  return () => sessionEndListeners.delete(listener);
}

/** A 401: the session ended and the shell already shows the sign-in, so the caller reports nothing. */
export const sessionEnded = (error: unknown) => error instanceof HttpError && error.status === 401;

export async function api<T>(path: string, method = 'GET', body?: unknown, signal?: AbortSignal): Promise<T> {
  const csrf = method === 'GET' ? '' : csrfToken;
  let response: Response;
  try {
    response = await fetch(`/api/v1${path}`, {
      method,
      credentials: 'same-origin',
      signal,
      headers: { ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}), ...(csrf ? { 'X-CSRF-Token': csrf } : {}) },
      ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
    });
  } catch (error) {
    if (error instanceof DOMException && error.name === 'AbortError') throw error;
    throw new HttpError(0, 'Verbindung unterbrochen. Bitte erneut versuchen.');
  }
  const data = response.status === 204 ? null : await response.json().catch(() => null);
  if (!response.ok) {
    const error = new HttpError(response.status, data?.error ?? 'Die Anfrage konnte nicht abgeschlossen werden.', data?.code);
    if (response.status === 401 && csrfToken) {
      csrfToken = '';
      for (const listener of sessionEndListeners) listener(error);
    }
    throw error;
  }
  return data as T;
}

/**
 * Daily request budget of one shop; the server always sends every field.
 */
export interface FetchBudget {
  used: number;
  limit: number;
  /** Where the limit comes from: 'setting' (Key-Shops), 'env' (environment variable) or 'default'. */
  limit_source: string;
  /** Requests per day the current wishlist needs. */
  demand_per_day: number;
  /** Planned spacing between two requests in seconds ("alle 3 Min."). */
  pace_seconds: number;
  /** Unix seconds of the next planned request. */
  next_at: number | null;
  /** Requests per hour of today, 24 entries (index 0 = 00:00 local server time). */
  by_hour: number[];
}
/** GET /status/fetch: queue, budget and pauses per shop (times in Unix seconds). */
export interface FetchShopStatus {
  source: string;
  name?: string;
  mode?: 'server' | 'browser' | null;
  enabled: boolean;
  last_success_at: number | null;
  last_error: string | null;
  paused_until: number | null;
  budget: FetchBudget;
  backlog: { due: number; requested: number; products: number; searches: number };
  oldest_due_at: number | null;
  next_due_at: number | null;
  worker_seen_at: number | null;
  /**
   * The shop answers, but its pages give no readable price (1.6.1): products affected, products that had a price before, and
   * when a price was last read. Null while prices can be read.
   */
  unreadable?: { affected: number; products: number; since: number | null } | null;
}
/** One row of the job log: kind is 'product' | 'search' | 'discovery', outcome is 'ok' or an error code (network, not_found, rate_limited, access_denied, invalid_response). */
interface FetchRun {
  source: string;
  via?: 'browser';
  kind: string;
  wish_id: string | null;
  link_id: number | null;
  started_at: number;
  duration_ms: number;
  outcome: string;
  detail: string | null;
}
/** `paused_at`: the owner paused the automatic checks at this time (0.7.0); null or missing while they run. */
/** One of the next fetches the scheduler will run (0.8.3): `due_at` is the estimated start, `requested` a manual refresh. */
export interface UpcomingFetch {
  source: string;
  kind: string;
  wish_id: string | null;
  link_id: number | null;
  game: string | null;
  region: string | null;
  search_page: number | null;
  due_at: number;
  requested: boolean;
}
export interface FetchStatusResponse {
  paused_at?: number | null;
  shops: FetchShopStatus[];
  errors_24h: number;
  recent_runs: FetchRun[];
  upcoming?: UpcomingFetch[];
  upcoming_paused?: boolean;
}
/** A page of a filtered, searched list (0.8.3: Log and the fetch runs). */
export interface Paged {
  total: number;
  page: number;
  per_page: number;
}
export type LogLevel = 'info' | 'warn' | 'error';
interface LogEntry {
  id: number;
  at: number;
  level: LogLevel;
  area: string;
  message: string;
}
/** GET /log: the event log of the last 7 days. */
export interface LogPage extends Paged {
  entries: LogEntry[];
}
/** GET /status/fetch/runs: the fetch runs with the game they were for. */
interface RunEntry extends FetchRun {
  id: number;
  game: string | null;
  region: string | null;
  /** What the fetch before found when this one found something else (1.1.7, product runs; same format as `detail`). */
  previous: string | null;
}
export interface RunPage extends Paged {
  runs: RunEntry[];
}
/** Event on window after the automatic checks were paused or resumed, so every status view reloads at once. */
export const FETCH_STATUS_CHANGED = 'keyhunter:fetch-status';
/** The shopping cart changed (0.8.0): the navigation reads its count again. */
export const CART_CHANGED = 'keyhunter:cart';
/** Own tags changed (1.3.0): the list filter and the settings read them again. */
export const TAGS_CHANGED = 'keyhunter:tags';

/** Delivery of one alert through one channel (0.9.0); `error` is the short reason of the last failure, never a secret. */
export interface AlertDelivery {
  channel: string;
  name: string;
  state: string;
  attempts: number;
  error: string | null;
}
/** GET /alerts: the active channels ("Telegram", "E-Mail") and the delivery log (wish_id is null for test messages). */
export interface AlertEvent {
  id: number;
  wish_id: string | null;
  state: string;
  observed_at: number;
  sent_at: number | null;
  cents: number | null;
  attempts: number;
  deliveries?: AlertDelivery[];
}
export interface AlertOverview {
  configured: boolean;
  channels?: string[];
  rules: unknown[];
  events: AlertEvent[];
}

export type ChannelKind = 'ntfy' | 'telegram' | 'discord' | 'email' | 'gotify' | 'pushover' | 'webhook';
/**
 * GET /alerts/channels (0.9.0): one entry per built-in channel. `settings` holds the visible values; `secrets` only says
 * which secret is stored (tokens, passwords and secret URLs are never returned). `from_file`: ntfy served by /config/ntfy.env.
 */
export interface ChannelView {
  kind: ChannelKind;
  name: string;
  enabled: boolean;
  configured: boolean;
  active: boolean;
  from_file: boolean;
  settings: Record<string, string>;
  secrets: Record<string, boolean>;
}
