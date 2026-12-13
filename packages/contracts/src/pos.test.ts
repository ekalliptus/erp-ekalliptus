import assert from 'node:assert/strict';
import { it } from 'node:test';
import {
  accountFor,
  changeFor,
  computeCatalogUnitPrice,
  createKeypadState,
  formatCatalogLineName,
  moneyFromKeypad,
  parseMoney,
  posTotals,
  suggestDenominations,
  validateSale,
  type PosCartItem,
} from './pos';

const item = (over: Partial<PosCartItem> = {}): PosCartItem => ({
  key: 'a',
  inventory_item_id: 'p1',
  sku: 'SKU-1',
  item_name: 'Kertas HVS A4',
  unit: 'rim',
  unit_price: 50000,
  qty: 2,
  max_stock: 10,
  ...over,
});

it('adds up a cart the way the server does, in whole rupiah', () => {
  const t = posTotals([item(), item({ key: 'b', inventory_item_id: 'p2', unit_price: 2500, qty: 3 })]);
  assert.deepEqual(t, {
    subtotal: 107500,
    discountAmount: 0,
    taxable: 107500,
    taxAmount: 0,
    totalAmount: 107500,
    itemCount: 5,
  });
});

it('rounds a percentage discount down and never discounts below zero', () => {
  const cart = [item({ unit_price: 9999, qty: 1 })];
  assert.equal(posTotals(cart, { type: 'percent', value: 10 }, 0).discountAmount, 999);
  assert.equal(posTotals(cart, { type: 'percent', value: 150 }).discountAmount, 9999);
  assert.equal(posTotals(cart, { type: 'amount', value: 50000 }).discountAmount, 9999);
  assert.equal(posTotals(cart, { type: 'amount', value: -5 }).discountAmount, 0);
});

it('applies tax to the amount after the discount', () => {
  const t = posTotals([item({ unit_price: 100000, qty: 1 })], { type: 'amount', value: 10000 }, 11);
  assert.deepEqual(
    { discountAmount: t.discountAmount, taxable: t.taxable, taxAmount: t.taxAmount, totalAmount: t.totalAmount },
    { discountAmount: 10000, taxable: 90000, taxAmount: 9900, totalAmount: 99900 },
  );
});

it('refuses a sale that cannot be charged', () => {
  assert.equal(validateSale([], 0, 'cash', null), 'Keranjang masih kosong.');
  assert.equal(validateSale([item()], 0, 'cash', 0), 'Total transaksi harus lebih dari Rp 0.');
  assert.equal(validateSale([item()], 50000, 'cash', 49999), 'Uang diterima kurang dari total tagihan.');
  // An empty field is not a payment: the cashier must choose the amount or tap "Uang pas".
  assert.equal(validateSale([item()], 50000, 'cash', null), 'Uang diterima kurang dari total tagihan.');
  assert.equal(validateSale([item()], 50000, 'cash', 50000), null);
  assert.equal(validateSale([item()], 50000, 'qris', null), null);
  assert.equal(
    validateSale([item({ qty: 11, max_stock: 10 })], 50000, 'qris', null),
    'Jumlah Kertas HVS A4 melebihi stok yang tersedia (10 rim).',
  );
});

it('gives change only when the customer paid enough', () => {
  assert.equal(changeFor(125000, 150000), 25000);
  assert.equal(changeFor(125000, 125000), 0);
  assert.equal(changeFor(125000, 100000), 0);
});

it('turns keypad digits into rupiah the way a till does, one digit per key', () => {
  const type = (keys: string) => keys.split('').reduce((k, key) => k.push(key), createKeypadState()).digits;

  assert.equal(type(''), '');
  // Each key adds a digit on the right: 1-0-0 is one hundred rupiah, 1-0-0-0-0-0 is one hundred thousand.
  assert.equal(moneyFromKeypad(type('100')), 100);
  assert.equal(moneyFromKeypad(type('100000')), 100000);
  // A leading zero is dropped, so nothing is shown as "007".
  assert.equal(type('007'), '7');
  // At most nine digits, and only single digits are accepted as keys.
  assert.equal(type('1234567891'), '123456789');

  const typed = createKeypadState().push('1').push('2').push('3');
  assert.equal(typed.backspace().backspace().digits, '1');
  assert.equal(typed.clear().digits, '');
  assert.equal(typed.push('12').digits, '123');
  assert.equal(moneyFromKeypad(''), 0);
});

it('parses typed money and ignores junk', () => {
  assert.equal(parseMoney('12.500'), 12500);
  assert.equal(parseMoney('Rp 12,500'), 12500);
  assert.equal(parseMoney('  0 '), 0);
  assert.equal(parseMoney('abc'), null);
  assert.equal(parseMoney(''), null);
  assert.equal(parseMoney('-500'), null);
});

it('suggests the fewest standard notes and coins for a cash top-up', () => {
  assert.deepEqual(suggestDenominations(75000), [50000, 20000, 5000]);
  assert.deepEqual(suggestDenominations(13700), [10000, 2000, 1000, 500, 200]);
  assert.deepEqual(suggestDenominations(0), []);
  assert.deepEqual(suggestDenominations(50), [50]);
});

it('books each payment method into an account of a matching type, never a mismatched one', () => {
  const cash = { id: 'cash-1', name: 'Kas Tunai', type: 'cash' };
  const qris = { id: 'qris-1', name: 'QRIS Toko', type: 'qris' };
  const bank = { id: 'bank-1', name: 'BCA Toko', type: 'bank' };
  const wallet = { id: 'wallet-1', name: 'OVO', type: 'ewallet' };

  // Cash goes to the cash account even when another account comes first in the list.
  assert.equal(accountFor('cash', [qris, cash]), 'cash-1');
  // Card and wallet methods settle into the bank account.
  assert.equal(accountFor('qris', [cash, bank]), 'bank-1');
  assert.equal(accountFor('transfer', [cash, bank]), 'bank-1');
  assert.equal(accountFor('ewallet', [cash, bank, wallet]), 'wallet-1');
  // A dedicated QRIS or wallet account is preferred over the bank when it exists.
  assert.equal(accountFor('qris', [cash, bank, qris]), 'qris-1');

  // Nothing suitable: no account, rather than money landing in the wrong book.
  assert.equal(accountFor('cash', [bank, qris, wallet]), null);
  assert.equal(accountFor('qris', [cash, wallet]), null);
  assert.equal(accountFor('transfer', [cash, qris, wallet]), null);
  assert.equal(accountFor('ewallet', [cash, qris]), null);
  assert.equal(accountFor('qris', []), null);
  assert.equal(accountFor('cash', [{ id: 'x', name: 'Tanpa tipe', type: undefined }]), null);
});

it('adds custom add-on charge on top of fixed catalog price and formats line name', () => {
  assert.equal(computeCatalogUnitPrice(75000, 0), 75000);
  assert.equal(computeCatalogUnitPrice(75000, 150000), 225000);
  assert.equal(computeCatalogUnitPrice(75000, -5000), 75000);
  assert.equal(computeCatalogUnitPrice(75000, Number.NaN), 75000);

  assert.equal(formatCatalogLineName('Jasa Service HP', ''), 'Jasa Service HP');
  assert.equal(formatCatalogLineName('Jasa Service HP', null), 'Jasa Service HP');
  assert.equal(
    formatCatalogLineName('Jasa Service HP', '  Baterai iPhone 11  '),
    'Jasa Service HP (+ Baterai iPhone 11)',
  );
});
