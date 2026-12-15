import assert from 'node:assert/strict';
import { it } from 'node:test';
import {
  WEBSITE_ORDERS_PAGE_SIZE,
  formatOrderTimeWib,
  serviceTypeLabel,
  websiteOrdersPath,
  whatsappFollowUpUrl,
} from './websiteOrders';

const order = {
  customer_name: '  Budi Santoso ',
  whatsapp: '6281234567890',
  service_type: 'mobile' as const,
};

it('asks the backend for the newest page with limit and offset', () => {
  assert.equal(WEBSITE_ORDERS_PAGE_SIZE, 30);
  assert.equal(websiteOrdersPath(0), '/api/website-orders?limit=30&offset=0');
  assert.equal(websiteOrdersPath(60, 10), '/api/website-orders?limit=10&offset=60');
});

it('gives every service an Indonesian label and keeps unknown values readable', () => {
  assert.equal(serviceTypeLabel('website'), 'Website');
  assert.equal(serviceTypeLabel('mobile'), 'Aplikasi Mobile');
  assert.equal(serviceTypeLabel('maintenance'), 'Maintenance');
  assert.equal(serviceTypeLabel('service_device'), 'service_device');
});

it('opens WhatsApp only for a normalized Indonesian number, with a greeting', () => {
  const url = whatsappFollowUpUrl(order);
  assert.ok(url);
  const parsed = new URL(url);
  assert.equal(parsed.origin, 'https://wa.me');
  assert.equal(parsed.pathname, '/6281234567890');
  const text = parsed.searchParams.get('text') ?? '';
  assert.match(text, /^Halo Budi Santoso,/);
  assert.match(text, /Aplikasi Mobile/);

  // Anything the backend did not normalize must not become a link to a stranger's number.
  for (const whatsapp of ['081234567890', '+6281234567890', '62 812 3456', '62123', '62'.padEnd(16, '1'), '6281234567890/../x', '']) {
    assert.equal(whatsappFollowUpUrl({ ...order, whatsapp }), null, whatsapp);
  }
});

it('shows the order time in Asia/Jakarta with a WIB suffix', () => {
  assert.equal(formatOrderTimeWib('2026-12-14T02:30:00Z'), '14 Des 2026, 09.30 WIB');
  // Late UTC evening is already the next day in Jakarta.
  assert.equal(formatOrderTimeWib('2026-12-31T18:05:00Z'), '01 Jan 2027, 01.05 WIB');
  assert.equal(formatOrderTimeWib('bukan tanggal'), '-');
});
