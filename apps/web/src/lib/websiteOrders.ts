/**
 * Labels, links, and times for the owner's "Pesanan Website" list.
 * Kept free of Vue so it can be checked directly.
 */
import type { WebsiteOrderRow, WebsiteOrderServiceType } from './api.ts';

export const WEBSITE_ORDERS_PAGE_SIZE = 30;

const SERVICE_TYPE_LABELS: Record<WebsiteOrderServiceType, string> = {
  website: 'Website',
  mobile: 'Aplikasi Mobile',
  maintenance: 'Maintenance',
};

// Same rule the public order form enforces: digits only, 62 prefix, 9-15 digits in total.
const NORMALIZED_WHATSAPP = /^62\d{7,13}$/;

const wibFormatter = new Intl.DateTimeFormat('id-ID', {
  day: '2-digit',
  month: 'short',
  year: 'numeric',
  hour: '2-digit',
  minute: '2-digit',
  timeZone: 'Asia/Jakarta',
});

export function websiteOrdersPath(offset: number, limit = WEBSITE_ORDERS_PAGE_SIZE): string {
  const qs = new URLSearchParams({ limit: String(limit), offset: String(offset) });
  return `/api/website-orders?${qs.toString()}`;
}

export function serviceTypeLabel(type: string): string {
  return SERVICE_TYPE_LABELS[type as WebsiteOrderServiceType] ?? type;
}

export function whatsappFollowUpUrl(
  order: Pick<WebsiteOrderRow, 'customer_name' | 'whatsapp' | 'service_type'>,
): string | null {
  if (!NORMALIZED_WHATSAPP.test(order.whatsapp)) return null;
  const text = `Halo ${order.customer_name.trim()}, kami dari Ekalliptus Digital. Terima kasih sudah mengirim pesanan ${serviceTypeLabel(order.service_type)} lewat website. Boleh kami bahas kebutuhannya lebih lanjut?`;
  return `https://wa.me/${order.whatsapp}?text=${encodeURIComponent(text)}`;
}

export function formatOrderTimeWib(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '-';
  return `${wibFormatter.format(date)} WIB`;
}
