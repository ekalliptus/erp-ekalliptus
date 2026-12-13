/**
 * The money rules of the cashier (POS), shared by the web and Android apps so both charge the same
 * amount the server records. Every amount is a whole number of rupiah.
 */

export type PosPaymentMethod = 'cash' | 'qris' | 'transfer' | 'ewallet';

export type PosDiscountType = 'none' | 'amount' | 'percent';

export type PosItemType = 'product' | 'service';

export interface PosDiscount {
  type: PosDiscountType;
  value: number;
}

export interface PosCartItem {
  key: string;
  inventory_item_id: string | null;
  sku: string | null;
  item_name: string;
  unit: string;
  unit_price: number;
  qty: number;
  /** Stock available in the chosen warehouse; `null` for an item typed in by hand or a service. */
  max_stock: number | null;
  item_type?: PosItemType;
  base_name?: string;
  base_price?: number;
  custom_addon?: number;
  addon_note?: string | null;
  allow_custom_price?: boolean;
}

export interface PosTotals {
  subtotal: number;
  discountAmount: number;
  taxable: number;
  taxAmount: number;
  totalAmount: number;
  itemCount: number;
}

/** Standard Indonesian notes and coins, largest first. */
export const CASH_DENOMINATIONS = [
  100000, 50000, 20000, 10000, 5000, 2000, 1000, 500, 200, 100, 50,
] as const;

/** Adds up a cart the way the server does: discount first, then tax on what is left. */
export function posTotals(
  cart: readonly PosCartItem[],
  discount: PosDiscount = { type: 'none', value: 0 },
  taxPercent = 0,
): PosTotals {
  const subtotal = cart.reduce((sum, item) => sum + item.unit_price * item.qty, 0);
  const asked = Math.max(0, Math.round(discount.value));
  let discountAmount = 0;
  if (discount.type === 'percent') discountAmount = Math.floor((subtotal * Math.min(100, asked)) / 100);
  if (discount.type === 'amount') discountAmount = Math.min(subtotal, asked);

  const taxable = Math.max(0, subtotal - discountAmount);
  const taxAmount = Math.floor((taxable * Math.max(0, taxPercent)) / 100);
  return {
    subtotal,
    discountAmount,
    taxable,
    taxAmount,
    totalAmount: taxable + taxAmount,
    itemCount: cart.reduce((sum, item) => sum + item.qty, 0),
  };
}

/** The change to hand back, or zero when the customer did not pay enough. */
export function changeFor(total: number, paid: number): number {
  return Math.max(0, Math.round(paid) - total);
}

/**
 * Why the sale cannot be charged yet, or `null` when it can. Cash needs the amount handed over,
 * so an empty field is not a payment; the other methods are settled for exactly the total.
 */
export function validateSale(
  cart: readonly PosCartItem[],
  total: number,
  paymentMethod: PosPaymentMethod,
  cashPaid: number | null,
): string | null {
  if (cart.length === 0) return 'Keranjang masih kosong.';
  const overStock = cart.find((item) => item.max_stock !== null && item.qty > item.max_stock);
  if (overStock) {
    return `Jumlah ${overStock.item_name} melebihi stok yang tersedia (${overStock.max_stock} ${overStock.unit}).`;
  }
  if (!(total > 0)) return 'Total transaksi harus lebih dari Rp 0.';
  if (paymentMethod === 'cash' && (cashPaid === null || cashPaid < total)) {
    return 'Uang diterima kurang dari total tagihan.';
  }
  return null;
}

/** A typed amount in rupiah. Returns `null` for anything that is not a non-negative number. */
export function parseMoney(raw: string): number | null {
  // Rupiah has no fractional part in practice, so both "." and "," are thousands separators:
  // "12.500" and "12,500" are twelve thousand five hundred.
  const text = raw.replace(/rp/gi, '').replace(/[\s.,]/g, '');
  if (!/^\d+$/.test(text)) return null;
  const value = Number(text);
  return Number.isSafeInteger(value) ? value : null;
}

/** The fewest standard notes and coins that add up to an amount. */
export function suggestDenominations(amount: number): number[] {
  let left = Math.max(0, Math.round(amount));
  const result: number[] = [];
  for (const note of CASH_DENOMINATIONS) {
    while (left >= note) {
      result.push(note);
      left -= note;
    }
  }
  return result;
}

/** The smallest note or coin, so change can always be given to the rupiah. */
export const SMALLEST_DENOMINATION = 50;

export interface KeypadState {
  digits: string;
  push(digit: string): KeypadState;
  backspace(): KeypadState;
  clear(): KeypadState;
}

/**
 * A cash keypad where each key adds a digit on the right, as real tills work: typing 1-2-5 gives
 * Rp125, not Rp1.250. Up to nine digits, which is enough for Rp999.999.999.
 */
export function createKeypadState(digits = ''): KeypadState {
  return {
    digits,
    push(digit: string) {
      if (!/^\d$/.test(digit) || digits.length >= 9) return this;
      return createKeypadState((digits + digit).replace(/^0+(?=\d)/, ''));
    },
    backspace() {
      return createKeypadState(digits.slice(0, -1));
    },
    clear() {
      return createKeypadState('');
    },
  };
}

/** What the keypad shows, in rupiah. */
export function moneyFromKeypad(digits: string): number {
  return digits === '' ? 0 : Number(digits);
}

/** A cashier account as the catalog lists it; `type` is one the server accepts: cash, bank, ewallet, qris. */
export interface PosAccount {
  id: string;
  name: string;
  type?: string | null;
}

/**
 * Which account types can receive the money of each payment method, best first.
 *
 * The same rule as `accountIdFor` in the Flutter app's `pos_catalog.dart` and
 * `ACCOUNT_KINDS_FOR_METHOD` in the Rust API; keep the three alike.
 */
const ACCOUNTS_FOR_METHOD: Record<PosPaymentMethod, readonly string[]> = {
  cash: ['cash'],
  qris: ['qris', 'bank'],
  transfer: ['bank'],
  ewallet: ['ewallet', 'bank'],
};

/**
 * The account a sale is booked into: one whose type matches the payment method, preferring the
 * dedicated kind (a QRIS account for a QRIS sale) over the bank.
 *
 * Returns `null` when nothing fits. Money must not land in an account of the wrong kind, so the
 * caller stops the sale instead of guessing.
 */
export function accountFor(
  method: PosPaymentMethod,
  accounts: readonly PosAccount[],
): string | null {
  const wanted = ACCOUNTS_FOR_METHOD[method];
  for (const type of wanted) {
    const match = accounts.find((account) => account.type === type);
    if (match) return match.id;
  }
  return null;
}

/**
 * Computes the effective unit price for a catalog product or service when an optional custom
 * add-on is added on top of its fixed base price (`sell_price`). Negative or non-finite add-ons
 * clamp to 0 so the fixed base price stays intact.
 */
export function computeCatalogUnitPrice(basePrice: number, customAddon: number): number {
  const cleanBase = Number.isFinite(basePrice) ? Math.max(0, Math.round(basePrice)) : 0;
  const cleanAddon = Number.isFinite(customAddon) ? Math.max(0, Math.round(customAddon)) : 0;
  return cleanBase + cleanAddon;
}

/** Formats a catalog line display name with an optional custom add-on note for the receipt. */
export function formatCatalogLineName(baseName: string, addonNote?: string | null): string {
  const cleanBase = baseName.trim();
  const cleanNote = (addonNote ?? '').trim();
  if (!cleanNote) return cleanBase;
  return `${cleanBase} (+ ${cleanNote})`;
}
