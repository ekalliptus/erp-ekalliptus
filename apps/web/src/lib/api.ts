import type {
  AiFeatureKey,
  AiProvider,
  PortfolioAvailabilityStatus,
  PortfolioCategory,
  PortfolioOfferType,
  PortfolioPriceType,
  RoleCode,
} from '@ekalliptus/contracts';
import type { PercentBasis } from '@ekalliptus/contracts/service-pricing';
import { WEB_APP_BUILD_NUMBER, WEB_APP_VERSION } from './appVersion.ts';
import { clearAccessTokenCache, getAccessToken } from './auth.ts';
import { websiteOrdersPath } from './websiteOrders.ts';

export const API_BASE_URL = (import.meta.env.VITE_API_BASE_URL || '').replace(/\/+$/, '');

export class ApiError extends Error {
  constructor(
    public readonly status: number,
    message: string,
    public readonly details?: unknown,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

function formatApiErrorMessage(payload: unknown, status: number): string {
  if (payload && typeof payload === 'object') {
    const obj = payload as Record<string, unknown>;
    if (typeof obj.error === 'string') return obj.error;
    if (obj.error && typeof obj.error === 'object') {
      const flat = obj.error as { formErrors?: string[]; fieldErrors?: Record<string, string[]> };
      const msgs = [
        ...(flat.formErrors ?? []),
        ...Object.entries(flat.fieldErrors ?? {}).flatMap(([field, errs]) =>
          errs.map((e) => `${field}: ${e}`),
        ),
      ];
      if (msgs.length > 0) return msgs.join('; ');
    }
    if (typeof obj.message === 'string') return obj.message;
  }
  return `Permintaan API gagal dengan status ${status}.`;
}

export async function apiFetch<T>(path: string, init: RequestInit = {}): Promise<T> {
  if (!API_BASE_URL) {
    throw new ApiError(500, 'VITE_API_BASE_URL belum dikonfigurasi.');
  }

  const perform = async (forceRefresh: boolean) => {
    const token = await getAccessToken(forceRefresh);
    const headers = new Headers(init.headers);
    headers.set('X-Platform', 'web');
    if (token) {
      headers.set('Authorization', `Bearer ${token}`);
    }
    if (init.body && typeof init.body === 'string' && !headers.has('Content-Type')) {
      headers.set('Content-Type', 'application/json');
    }
    return fetch(`${API_BASE_URL}${path}`, {
      ...init,
      headers,
    });
  };

  let res = await perform(false);
  if (res.status === 401) {
    clearAccessTokenCache();
    res = await perform(true);
  }

  const rawText = await res.text();
  let parsed: unknown = null;
  if (rawText) {
    try {
      parsed = JSON.parse(rawText);
    } catch {
      parsed = rawText;
    }
  }

  if (!res.ok) {
    throw new ApiError(res.status, formatApiErrorMessage(parsed, res.status), parsed);
  }

  return parsed as T;
}

export async function publicApiFetch<T>(path: string, init: RequestInit = {}): Promise<T> {
  if (!API_BASE_URL) {
    throw new ApiError(500, 'VITE_API_BASE_URL belum dikonfigurasi.');
  }
  const headers = new Headers(init.headers);
  headers.set('X-Platform', 'web');
  if (init.body && typeof init.body === 'string' && !headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json');
  }
  const res = await fetch(`${API_BASE_URL}${path}`, {
    ...init,
    headers,
  });
  const rawText = await res.text();
  let parsed: unknown = null;
  if (rawText) {
    try {
      parsed = JSON.parse(rawText);
    } catch {
      parsed = rawText;
    }
  }
  if (!res.ok) {
    throw new ApiError(res.status, formatApiErrorMessage(parsed, res.status), parsed);
  }
  return parsed as T;
}

export interface ClaimPreviewEmployee {
  employee_code: string;
  full_name: string;
  email: string;
  username: string | null;
  role_code: RoleCode;
  role_name: string;
}

export interface ClaimPreviewResponse {
  valid: boolean;
  employee: ClaimPreviewEmployee;
}

export interface EmployeeProfile {
  id: string;
  auth_user_id: string | null;
  role_id: string;
  employee_code: string;
  full_name: string;
  email: string;
  username: string | null;
  phone: string | null;
  base_salary: string;
  is_active: boolean;
  avatar_object_key: string | null;
  avatar_url?: string | null;
  created_at?: string;
}

export interface ProfileAuditEntry {
  id: string;
  module: string;
  action: string;
  platform: 'web' | 'flutter' | 'system';
  entity_id: string | null;
  created_at: string;
}

export interface PersonalAttendanceRecord {
  id: string;
  attendance_date: string;
  clock_in_at: string | null;
  clock_out_at: string | null;
  status: 'present' | 'late' | 'leave' | 'sick' | 'absent';
  approval_status: 'approved' | 'pending' | 'rejected';
  late_minutes: number;
  overtime_minutes: number;
  clock_in_method: string | null;
  office_name: string | null;
}

export interface PersonalPayrollSlip {
  item_id: string;
  payroll_run_id: string;
  period_start: string;
  period_end: string;
  run_status: 'draft' | 'approved' | 'paid';
  base_salary: string;
  allowances: string;
  overtime_pay: string;
  deductions: string;
  net_salary: string;
  has_pdf: boolean;
  paid_at: string | null;
}

export type RoleWorkspacePayload =
  | {
      kind: 'owner';
      executive_metrics: {
        total_cash_balance: string;
        active_employees_count: number;
        unclaimed_employees_count: number;
        office_locations_count: number;
        warehouses_count: number;
        pending_finance_tx: number;
        pending_attendance_approvals: number;
        draft_payroll_runs: number;
        approved_unpaid_payroll_runs: number;
        low_stock_alerts: number;
        audit_events_24h: number;
      };
      offices: OfficeLocation[];
      role_distribution: Array<{
        role_code: RoleCode;
        role_name: string;
        employee_count: number;
      }>;
    }
  | {
      kind: 'finance';
      finance_metrics: {
        total_cash_balance: string;
        active_accounts_count: number;
        pending_transactions_count: number;
        open_receivable_total: string;
        open_payable_total: string;
        month_income: string;
        month_expense: string;
        approved_payroll_to_pay: number;
      };
      accounts_preview: Array<{
        id: string;
        name: string;
        type: 'cash' | 'bank' | 'ewallet' | 'qris';
        balance: string;
      }>;
    }
  | {
      kind: 'warehouse';
      warehouse_metrics: {
        warehouses_count: number;
        active_items_count: number;
        low_stock_alerts: number;
        open_purchase_orders: number;
        my_movements_30d: number;
      };
      low_stock_preview: Array<{
        item_id: string;
        sku: string;
        name: string;
        unit: string;
        warehouse_name: string;
        qty: number;
        min_stock: number;
      }>;
      warehouses_list: Warehouse[];
    }
  | {
      kind: 'hr';
      hr_metrics: {
        active_employees_count: number;
        unclaimed_employees_count: number;
        present_today_count: number;
        pending_attendance_approvals: number;
        draft_payroll_runs: number;
        offices_count: number;
      };
      pending_leaves_preview: Array<{
        id: string;
        employee_id: string;
        employee_name: string;
        employee_code: string;
        attendance_date: string;
        status: string;
        note: string | null;
      }>;
      unclaimed_employees_preview: Array<{
        id: string;
        employee_code: string;
        full_name: string;
        email: string;
        role_name: string;
      }>;
    }
  | {
      kind: 'staff';
      staff_metrics: {
        offices_count: number;
        active_catalog_items: number;
      };
      offices: Array<{
        id: string;
        name: string;
        radius_meters: number;
        work_start_time: string;
        work_end_time: string;
      }>;
    };

export interface ProfileSummaryResponse {
  employee: EmployeeProfile & { avatar_url: string | null };
  face_enrollment?: FaceEnrollmentSummary;
  role: {
    code: RoleCode;
    name: string;
    description: string;
  };
  permissions: string[];
  platform: 'web' | 'flutter' | 'system';
  security: {
    registered_devices_count: number;
    device_platforms: {
      web: number;
      flutter: number;
    };
    unread_notifications: number;
    recent_audit_actions: ProfileAuditEntry[];
  };
  personal_attendance: {
    days_window: number;
    present_days: number;
    late_days: number;
    leave_days: number;
    sick_days: number;
    total_late_minutes: number;
    total_overtime_minutes: number;
    today: PersonalAttendanceRecord | null;
    recent_records: PersonalAttendanceRecord[];
  };
  personal_payroll: PersonalPayrollSlip[];
  role_workspace: RoleWorkspacePayload;
}

export interface MeResponse {
  employee: EmployeeProfile;
  role: RoleCode;
  role_name: string;
  permissions: string[];
  platform: 'web' | 'flutter' | 'system';
  kpis: {
    total_cash_balance: string;
    low_stock_alerts: number;
    pending_attendance_approvals: number;
    draft_payroll_runs: number;
  };
}

export interface FinanceAccount {
  id: string;
  name: string;
  type: 'cash' | 'bank' | 'ewallet' | 'qris';
  account_number: string | null;
  balance: string;
  is_active: boolean;
  created_at: string;
}

export interface FinanceCategory {
  id: string;
  name: string;
  kind: 'income' | 'expense';
}

export interface FinanceTransaction {
  id: string;
  account_id: string;
  target_account_id: string | null;
  category_id: string | null;
  type: 'income' | 'expense' | 'transfer';
  amount: string;
  description: string;
  reference_type: string | null;
  reference_id: string | null;
  receipt_object_key: string | null;
  status: 'pending' | 'posted' | 'void';
  created_by: string;
  approved_by: string | null;
  transacted_at: string;
  account_name: string;
  category_name: string | null;
}

export interface FinanceSummary {
  total_balance: string;
  total_income: string;
  total_expense: string;
  net_profit: string;
  open_receivable: string;
  open_payable: string;
  daily_cashflow: Array<{
    day: string;
    income: string;
    expense: string;
  }>;
}

export interface FinanceObligation {
  id: string;
  kind: 'receivable' | 'payable';
  counterparty_name: string;
  amount: string;
  paid_amount: string;
  due_date: string | null;
  status: 'open' | 'partial' | 'paid' | 'void';
  note: string | null;
  created_at: string;
}

export type PosPaymentMethod = 'cash' | 'qris' | 'transfer' | 'ewallet';
export type PosDiscountType = 'none' | 'amount' | 'percent';
export type PosCatalogItemType = 'product' | 'service';

export interface PosCatalogProduct {
  id: string;
  sku: string;
  barcode: string | null;
  name: string;
  unit: string;
  cost_price: string;
  sell_price: string;
  min_stock: number;
  image_object_key: string | null;
  is_active: boolean;
  item_type?: PosCatalogItemType;
  allow_custom_price?: boolean;
  stocks_by_warehouse: Record<string, number>;
  total_stock: number;
  /** From release 1.3.8; absent on an older API. For a service, `sell_price` is its base labor price. */
  base_minutes?: number;
  difficulty_points?: number;
  diagnosis_required?: boolean;
  service_category?: { code: string; name: string } | null;
  modifier_groups?: PosModifierGroup[];
}

export interface PosModifierOption {
  id: string;
  code?: string;
  name: string;
  adjustment_type: 'fixed' | 'percent';
  amount: string;
  percent_bp: number;
  extra_minutes: number;
  difficulty_points: number;
  is_default: boolean;
  /** Only in the Owner list (`GET /api/finance/pos/modifier-groups`); the catalog sends active ones. */
  is_active?: boolean;
}

export interface PosModifierGroup {
  id: string;
  code?: string;
  name: string;
  scope?: 'global' | 'service';
  selection: 'single' | 'multi';
  required: boolean;
  max_select: number | null;
  is_active?: boolean;
  options: PosModifierOption[];
}

export type WorkOrderStatus = 'pending_diagnosis' | 'in_progress' | 'ready' | 'invoiced' | 'cancelled';

export interface WorkOrderModifierRow {
  modifier_option_id: string | null;
  group_name: string;
  option_name: string;
  adjustment_type: 'fixed' | 'percent';
  amount: string;
  percent_bp: number;
  price_delta: string;
  extra_minutes: number;
  difficulty_points: number;
}

export interface WorkOrderItemRow {
  id: string;
  line_kind: 'service_labor' | 'sparepart';
  inventory_item_id: string | null;
  labor_item_id: string | null;
  sku: string | null;
  item_name: string;
  qty: number;
  base_price: string;
  unit_price: string;
  line_total: string;
  customer_supplied_part: boolean;
  minutes: number;
  difficulty_points: number;
  technician_note: string | null;
  modifiers: WorkOrderModifierRow[];
}

export interface WorkOrderRow {
  id: string;
  wo_number: string;
  status: WorkOrderStatus;
  customer_name: string;
  customer_phone: string | null;
  device_label: string;
  device_serial: string | null;
  complaint: string;
  received_with: string | null;
  technician_id: string | null;
  technician_name: string | null;
  created_by_name: string | null;
  estimate_min: string;
  estimate_max: string;
  total_amount: string;
  total_minutes: number;
  difficulty_points: number;
  sale_id: string | null;
  sale_number: string | null;
  cancel_reason: string | null;
  created_at: string;
  updated_at: string;
  invoiced_at: string | null;
  items: WorkOrderItemRow[];
}

export interface WorkOrderLineInput {
  service_id: string;
  option_ids: string[];
  customer_supplied_part: boolean;
  technician_note: string | null;
  parts: Array<{ inventory_item_id: string; qty: number }>;
}

export interface WorkOrderCheckoutInput {
  account_id: string;
  payment_method: PosPaymentMethod;
  paid_amount: number | null;
  warehouse_id: string | null;
  expected_total: number;
  qris_payment_id?: string | null;
}

/** A QRIS payment the cashier waits for; `paid` once the merchant's phone saw the money arrive. */
export interface QrisPayment {
  id: string;
  amount: number;
  auto_match: boolean;
  gross_amount: number;
  status: 'pending' | 'paid' | 'cancelled' | 'expired';
  confirmed_via: 'relay' | 'cashier' | null;
  sale_id: string | null;
}

export interface WorkOrderCreateInput {
  request_id?: string;
  status: 'in_progress' | 'pending_diagnosis';
  customer_name: string;
  customer_phone: string | null;
  device_label: string;
  device_serial: string | null;
  complaint: string;
  received_with: string | null;
  technician_id?: string | null;
  lines: WorkOrderLineInput[];
  parts: Array<{ inventory_item_id: string; qty: number }>;
  checkout?: WorkOrderCheckoutInput;
}

export interface WorkOrderPaidResponse {
  work_order: WorkOrderRow;
  sale: PosSaleRow | null;
  low_stock_alerts: Array<{ name: string; sku: string; qty: number }>;
}

export interface PosCatalogItemCreateInput {
  name: string;
  item_type: PosCatalogItemType;
  sell_price: number;
  cost_price?: number;
  unit?: string;
  allow_custom_price?: boolean;
  sku?: string | null;
  barcode?: string | null;
  min_stock?: number;
  initial_stock?: number;
  warehouse_id?: string | null;
}

export interface PosCatalogItemUpdateInput {
  name?: string;
  item_type?: PosCatalogItemType;
  sell_price?: number;
  cost_price?: number;
  unit?: string;
  allow_custom_price?: boolean;
  sku?: string;
  barcode?: string | null;
  min_stock?: number;
  is_active?: boolean;
  stock_qty?: number;
  warehouse_id?: string | null;
}

export interface PosCatalogResponse {
  warehouses: Warehouse[];
  default_warehouse_id: string | null;
  accounts: FinanceAccount[];
  products: PosCatalogProduct[];
  /** What a percent option is a percent of; absent before release 1.3.8. */
  percent_basis?: PercentBasis;
}

export interface PosSaleItemRow {
  id: string;
  sale_id: string;
  inventory_item_id: string | null;
  sku: string | null;
  item_name: string;
  unit: string;
  qty: number;
  unit_price: string;
  unit_cost: string;
  line_total: string;
  /** Set when the line was charged through a work order; its options follow. */
  work_order_item_id?: string | null;
  modifiers?: WorkOrderModifierRow[];
}

export interface PosSaleRow {
  id: string;
  sale_number: string;
  warehouse_id: string | null;
  warehouse_name: string | null;
  account_id: string;
  account_name: string;
  finance_transaction_id: string | null;
  cashier_id: string;
  cashier_name: string;
  customer_name: string | null;
  payment_method: PosPaymentMethod;
  subtotal: string;
  discount_type: PosDiscountType;
  discount_value: string;
  discount_amount: string;
  tax_percent: number;
  tax_amount: string;
  total_amount: string;
  paid_amount: string;
  change_amount: string;
  status: 'completed' | 'void';
  note: string | null;
  void_reason: string | null;
  voided_at: string | null;
  created_at: string;
  items: PosSaleItemRow[];
}

export interface PosSalesReport {
  today_revenue: string;
  today_count: number;
  today_avg_ticket: string;
  period_revenue: string;
  period_count: number;
  period_discount_total: string;
  period_tax_total: string;
  void_count: number;
  by_payment_method: Record<PosPaymentMethod, { count: number; total: string }>;
  top_products: Array<{
    sku: string;
    item_name: string;
    unit: string;
    qty_sold: number;
    revenue: string;
  }>;
  accounts: FinanceAccount[];
}

export interface PosSalesResponse {
  sales: PosSaleRow[];
  report: PosSalesReport;
}

export interface Warehouse {
  id: string;
  name: string;
  address: string | null;
  is_default: boolean;
}

export interface InventoryItem {
  id: string;
  sku: string;
  barcode: string | null;
  name: string;
  unit: string;
  cost_price: string;
  sell_price: string;
  min_stock: number;
  image_object_key: string | null;
  is_active: boolean;
  created_at: string;
}

export interface InventoryStockRow {
  item_id: string;
  sku: string;
  barcode: string | null;
  name: string;
  unit: string;
  cost_price: string;
  sell_price: string;
  min_stock: number;
  image_object_key: string | null;
  is_active: boolean;
  warehouse_id: string;
  warehouse_name: string;
  qty: number;
  is_low_stock: boolean;
}

export interface StockMovementRow {
  id: string;
  item_id: string;
  item_name: string;
  sku: string;
  warehouse_id: string;
  warehouse_name: string;
  movement_type: 'in' | 'out' | 'adjustment' | 'transfer';
  qty_delta: number;
  unit_cost: string;
  note: string | null;
  created_by: string;
  created_at: string;
}

export interface SupplierRow {
  id: string;
  name: string;
  email: string | null;
  phone: string | null;
  address: string | null;
}

export interface PurchaseOrderRow {
  id: string;
  po_number: string;
  supplier_id: string;
  supplier_name: string;
  warehouse_id: string;
  warehouse_name: string;
  status: 'draft' | 'ordered' | 'received' | 'cancelled';
  total_amount: string;
  note: string | null;
  created_at: string;
}

export interface OfficeLocation {
  id: string;
  name: string;
  latitude: number;
  longitude: number;
  radius_meters: number;
  work_start_time: string;
  work_end_time: string;
}

export interface AttendanceDeviceInfo {
  brand?: string | null;
  model?: string | null;
  manufacturer?: string | null;
  os_version?: string | null;
  platform?: string | null;
  device_id?: string | null;
  is_physical_device?: boolean | null;
  local_ip?: string | null;
  gps_accuracy_meters?: number | null;
  is_mocked_gps?: boolean | null;
  biometric_type?: string | null;
  face_similarity_percent?: number | null;
}

export type FaceModel = 'web_faceapi_128d' | 'mobile_facenet_192d';

export interface FaceEnrollmentSummary {
  enrolled: boolean;
  enrolled_at: string | null;
  models: FaceModel[];
  has_reference_photo: boolean;
  reference_photo_url?: string | null;
  sample_count?: number;
  poses?: string[];
  is_multi_pose?: boolean;
}

export type FaceStatusResponse = FaceEnrollmentSummary;

export interface FaceVerifyResponse {
  enrolled: boolean;
  model_enrolled: boolean;
  matched: boolean;
  similarity_percent: number;
  distance: number;
  threshold: number;
}

export interface AttendanceRecord {
  id: string;
  employee_id: string;
  employee_name: string;
  employee_code: string;
  office_id: string | null;
  office_name: string | null;
  attendance_date: string;
  clock_in_at: string | null;
  clock_out_at: string | null;
  clock_in_lat: number | null;
  clock_in_lng: number | null;
  clock_out_lat: number | null;
  clock_out_lng: number | null;
  clock_in_selfie_key: string | null;
  clock_out_selfie_key: string | null;
  clock_in_method: string | null;
  clock_out_method: string | null;
  clock_in_ip: string | null;
  clock_out_ip: string | null;
  clock_in_device: AttendanceDeviceInfo | null;
  clock_out_device: AttendanceDeviceInfo | null;
  status: 'present' | 'late' | 'leave' | 'sick' | 'absent';
  late_minutes: number;
  overtime_minutes: number;
  note: string | null;
  approval_status: 'approved' | 'pending' | 'rejected';
  approved_by: string | null;
}

export interface PayrollRunRow {
  id: string;
  period_start: string;
  period_end: string;
  status: 'draft' | 'approved' | 'paid';
  total_disbursed: string;
  finance_account_id: string | null;
  approved_by: string | null;
  paid_at: string | null;
  created_at: string;
}

export interface PayrollItemRow {
  id: string;
  payroll_run_id: string;
  employee_id: string;
  employee_code: string;
  full_name: string;
  email: string;
  base_salary: string;
  allowances: string;
  overtime_pay: string;
  deductions: string;
  net_salary: string;
  slip_pdf_object_key: string | null;
  finance_transaction_id: string | null;
}

export interface RolePermission {
  id: string;
  module: string;
  action: string;
}

export interface RoleWithPermissions {
  id: string;
  code: RoleCode;
  name: string;
  description: string | null;
  permissions: RolePermission[];
}

export interface EmployeeRow extends EmployeeProfile {
  role_code: RoleCode;
  role_name: string;
  has_claim_code?: boolean;
  face_enrolled?: boolean;
  face_enrolled_at?: string | null;
  created_at: string;
}

export interface AuditLogRow {
  id: string;
  actor_id: string | null;
  actor_name: string | null;
  actor_email: string | null;
  platform: 'web' | 'flutter' | 'system';
  module: string;
  action: string;
  entity_id: string | null;
  before_data: unknown;
  after_data: unknown;
  created_at: string;
}

export interface SystemResetPreviewResponse {
  counts: Record<string, number>;
  total_rows: number;
  accounts_to_zero: number;
  preserved_summary: {
    portfolio_projects: number;
    app_releases: number;
    employees: number;
    ai_feature_configs: number;
    print_devices: number;
  };
}

export interface SystemResetResultResponse {
  ok: boolean;
  deleted_counts: Record<string, number>;
  total_deleted: number;
  accounts_zeroed: number;
  storage_objects_deleted: number;
}

export type RealtimeFeed =
  | 'erp:finance'
  | 'erp:inventory'
  | 'erp:attendance'
  | 'erp:printer'
  | 'erp:blog'
  | 'erp:portfolio'
  | 'finance_accounts'
  | 'finance_transactions'
  | 'inventory_stocks'
  | 'attendances';

export interface NotificationItem {
  id: string;
  recipient_auth_user_id: string;
  module: string;
  event_type: string;
  title: string;
  body: string;
  entity_id: string | null;
  read_at: string | null;
  created_at: string;
}

export interface NotificationsResponse {
  notifications: NotificationItem[];
  unread: number;
}

export interface AppReleaseRow {
  id: string;
  platform: 'android' | 'web';
  version: string;
  build_number: number;
  title: string;
  changelog: string[];
  download_url: string | null;
  file_object_key?: string | null;
  file_size_bytes?: string | null;
  file_sha256?: string | null;
  has_apk?: boolean;
  is_mandatory: boolean;
  is_published: boolean;
  published_at: string;
  created_at?: string;
}

export interface AppVersionCheckResponse {
  platform: 'android' | 'web';
  current_version: string;
  current_build: number;
  has_update: boolean;
  latest: AppReleaseRow | null;
  pending_releases: AppReleaseRow[];
  releases: AppReleaseRow[];
}

export interface PortfolioProjectRow {
  id: string;
  slug: string;
  title: string;
  tagline: string;
  summary: string;
  category: PortfolioCategory;
  offer_type: PortfolioOfferType;
  availability_status: PortfolioAvailabilityStatus;
  price_type: PortfolioPriceType;
  price_amount: string | null;
  original_price_amount: string | null;
  currency: string;
  client_name: string | null;
  delivery_estimate: string | null;
  demo_url: string | null;
  cover_image_key: string | null;
  cover_image_url: string | null;
  cover_preview_url: string | null;
  gallery_image_keys: string[];
  gallery_image_urls: string[];
  gallery_preview_urls: string[];
  tech_stack: string[];
  highlights: string[];
  whatsapp_prefill: string | null;
  is_featured: boolean;
  is_published: boolean;
  sort_order: number;
  published_at: string | null;
  created_at: string;
  updated_at: string;
  public_url: string;
}

export interface CreatePortfolioPayload {
  title: string;
  slug?: string;
  tagline?: string;
  summary?: string;
  category: PortfolioCategory;
  offer_type: PortfolioOfferType;
  availability_status: PortfolioAvailabilityStatus;
  price_type: PortfolioPriceType;
  price_amount?: number | string | null;
  original_price_amount?: number | string | null;
  client_name?: string | null;
  delivery_estimate?: string | null;
  demo_url?: string | null;
  cover_image_key?: string | null;
  cover_image_url?: string | null;
  gallery_image_keys?: string[];
  gallery_image_urls?: string[];
  tech_stack?: string[];
  highlights?: string[];
  whatsapp_prefill?: string | null;
  is_featured?: boolean;
  is_published?: boolean;
  sort_order?: number;
}

export type UpdatePortfolioPayload = Partial<CreatePortfolioPayload>;

export type BlogPostStatus = 'draft' | 'published';

export interface BlogPostRow {
  id: string;
  slug: string;
  locale: 'id' | 'en';
  title: string;
  description: string;
  body_html: string;
  publish_date: string;
  update_date: string | null;
  category: string;
  tags: string[];
  author: string;
  image_key: string | null;
  image: string | null;
  image_alt: string | null;
  featured: boolean;
  seo_meta_title: string | null;
  seo_meta_description: string | null;
  seo_noindex: boolean;
  status: BlogPostStatus;
  created_by: string | null;
  updated_by: string | null;
  created_at: string;
  updated_at: string;
  image_preview_url: string | null;
  public_url: string;
}

export interface BlogPostUpsertPayload {
  title: string;
  slug?: string;
  locale?: 'id' | 'en';
  description?: string;
  body_html?: string;
  publish_date?: string;
  category?: string;
  tags?: string[];
  author?: string;
  image_key?: string | null;
  image?: string | null;
  image_alt?: string | null;
  featured?: boolean;
  seo_meta_title?: string | null;
  seo_meta_description?: string | null;
  seo_noindex?: boolean;
  status?: BlogPostStatus;
}

export interface CapturePortfolioDemoResponse {
  demo_url: string;
  hostname: string;
  desktop:
    | {
        ok: true;
        object_key: string;
        preview_url: string;
        provider: string;
        bytes: number;
      }
    | { ok: false; reason: string }
    | null;
  mobile:
    | {
        ok: true;
        data_url: string;
        mime: string;
        provider: string;
        bytes: number;
      }
    | { ok: false; reason: string }
    | null;
  subpage?:
    | {
        ok: true;
        object_key: string;
        preview_url: string;
        provider: string;
        bytes: number;
        source_url?: string;
      }
    | { ok: false; reason: string }
    | null;
  og_image?:
    | {
        ok: true;
        object_key: string;
        preview_url: string;
        provider: string;
        bytes: number;
        source_url?: string;
      }
    | { ok: false; reason: string }
    | null;
}

export interface AiProviderPresetView {
  label: string;
  endpoint: string;
  defaultModel: string;
  suggestedModels: string[];
}

export interface AiFeatureConfigView {
  feature_key: AiFeatureKey;
  is_enabled: boolean;
  provider: AiProvider;
  custom_endpoint: string | null;
  model: string;
  has_api_key: boolean;
  api_key_masked: string;
  use_shared_key: boolean;
  system_prompt: string;
  temperature: number;
  max_tokens: number;
  assistant_name: string;
  greeting_message: string;
  handoff_phrases: string[];
  fallback_messages: string[];
  extra_instructions: string;
  updated_at: string;
}

export interface AiConfigResponse {
  presets: Record<AiProvider, AiProviderPresetView>;
  configs: {
    consult: AiFeatureConfigView | null;
    portfolio_autofill: AiFeatureConfigView | null;
    blog_autofill: AiFeatureConfigView | null;
    blog_cover: AiFeatureConfigView | null;
  };
}

export interface UpdateAiConfigPayload {
  feature_key: AiFeatureKey;
  is_enabled: boolean;
  provider: AiProvider;
  custom_endpoint?: string | null;
  model: string;
  api_key?: string | null;
  clear_api_key?: boolean;
  use_shared_key?: boolean;
  system_prompt: string;
  temperature: number;
  max_tokens: number;
  assistant_name?: string;
  greeting_message?: string;
  handoff_phrases?: string[];
  fallback_messages?: string[];
  extra_instructions?: string;
}

export interface AiTestResponse {
  ok: boolean;
  provider: AiProvider;
  model: string;
  latency_ms: number;
  usage?: {
    prompt_tokens: number | null;
    completion_tokens: number | null;
    total_tokens: number | null;
  };
  reply?: string;
  parsed_preview?: PortfolioAutofillDraft | BlogAutofillDraft | BlogCoverArtDirection | null;
  error?: string;
}

export interface AiUsageLogRow {
  id: string;
  feature_key: AiFeatureKey;
  provider: string;
  model: string;
  status: string;
  latency_ms: number;
  prompt_tokens: number | null;
  completion_tokens: number | null;
  total_tokens: number | null;
  error_message: string | null;
  source: string;
  created_at: string;
}

export interface AiLogsResponse {
  summary_7d: {
    total: number;
    success: number;
    failed: number;
    avg_latency_ms: number;
    total_tokens: number;
  };
  logs: AiUsageLogRow[];
}

export interface PortfolioAutofillRequest {
  brief?: string;
  title?: string;
  category?: PortfolioCategory;
  demo_url?: string;
  tech_stack_hint?: string;
  language?: 'id' | 'en';
}

export interface PortfolioAutofillDraft {
  title: string;
  slug: string;
  tagline: string;
  summary: string;
  category: PortfolioCategory;
  offer_type: PortfolioOfferType;
  availability_status: PortfolioAvailabilityStatus;
  price_type: PortfolioPriceType;
  price_amount: string | null;
  delivery_estimate: string;
  client_name: string;
  demo_url?: string | null;
  tech_stack: string[];
  highlights: string[];
  whatsapp_prefill: string;
}

export interface PortfolioAutofillResponse {
  ok: true;
  draft: PortfolioAutofillDraft;
  meta: {
    provider: AiProvider;
    model: string;
    latency_ms: number;
    total_tokens: number | null;
    source_url_fetched?: string | null;
  };
}

export interface AiRouterModelInfo {
  id: string;
  is_image_capable: boolean;
}

export interface AiRouterModelsResponse {
  ok: true;
  provider: string;
  models: AiRouterModelInfo[];
  image_models: string[];
}

export interface BlogAutofillRequest {
  brief?: string;
  title?: string;
  category?: string;
  keywords_hint?: string;
  tone?: string;
  language?: 'id' | 'en';
}

export interface BlogAutofillDraft {
  title: string;
  slug: string;
  category: string;
  description: string;
  body_html: string;
  tags: string[];
  image_alt: string;
  seo_meta_title: string;
  seo_meta_description: string;
  cover_prompt: string;
}

export interface BlogAutofillResponse {
  ok: true;
  draft: BlogAutofillDraft;
  meta: {
    provider: string;
    model: string;
    latency_ms: number;
    total_tokens: number | null;
  };
}

export interface BlogCoverArtDirection {
  eyebrow: string;
  headline: string;
  subtitle: string;
  motif: string;
  palette: string;
  accent_chips: string[];
  metric_badge: string;
  image_alt: string;
  image_prompt: string;
}

export interface BlogCoverRequest {
  post_id?: string;
  title?: string;
  slug?: string;
  category?: string;
  description?: string;
  tags?: string[];
  custom_prompt?: string;
  style?: string;
  theme?: 'dark' | 'light';
  mode?: 'auto' | 'raster' | 'studio';
  model_override?: string;
  apply_to_post?: boolean;
}

export interface BlogCoverResponse {
  ok: true;
  mode: 'raster_ai' | 'ai_studio';
  provider: string;
  model: string;
  latency_ms: number;
  used_prompt: string;
  image_alt: string;
  art_direction: BlogCoverArtDirection;
  image_key: string | null;
  image_preview_url: string | null;
  svg: string | null;
  raster_notice: string | null;
}

export interface PrintInkLevel {
  name: string;
  level: number | null;
  color?: string | null;
}

export interface PrintDeviceRow {
  id: string;
  device_name: string;
  host: string | null;
  mdns_host: string | null;
  model: string;
  is_active: boolean;
  is_online: boolean;
  last_heartbeat_at: string | null;
  printer_state: string;
  printer_state_reasons: string[];
  ink_levels: PrintInkLevel[];
  openwa_status: 'connected' | 'qr_required' | 'disconnected' | string;
  openwa_qr_code?: string | null;
  openwa_link_code?: string | null;
  openwa_qr_updated_at?: string | null;
  dry_run_mode?: boolean;
  pending_command?: string | null;
  pending_command_at?: string | null;
  last_command_result?: string | null;
  capabilities?: { maintenance_actions?: PrintMaintenanceAction[] } & Record<string, unknown>;
  created_at: string;
  updated_at: string;
}

export type PrintMaintenanceAction =
  | 'clean_1'
  | 'clean_2'
  | 'clean_3'
  | 'verify_page'
  | 'quality_report'
  | 'align'
  | 'status_report'
  | 'paper_feed_clean'
  | 'smear_clean';

export interface PrintMaintenanceRun {
  id: string;
  action: PrintMaintenanceAction;
  status: 'queued' | 'running' | 'succeeded' | 'failed' | 'needs_scan' | 'unknown';
  requested_by_name: string | null;
  requested_at: string;
  started_at: string | null;
  finished_at: string | null;
  message: string | null;
}

export interface PrintMaintenanceOverview {
  actions: PrintMaintenanceAction[];
  available: boolean;
  busy: boolean;
  history: PrintMaintenanceRun[];
}

export interface PrintPricingRuleRow {
  id: string;
  paper_size: 'a4' | 'f4' | 'legal' | 'letter' | 'a5' | '4x6' | '5x7';
  color_mode: 'color' | 'mono';
  price_per_page: string;
  duplex_discount_per_page: string;
  currency: string;
  is_active: boolean;
  updated_at: string;
}

export type PrintJobStatus =
  | 'pending_approval'
  | 'approved'
  | 'queued'
  | 'printing'
  | 'printed'
  | 'rejected'
  | 'failed'
  | 'cancelled';

export interface PrintJobRow {
  id: string;
  job_code: string;
  source: 'whatsapp' | 'manual_web' | 'manual_mobile';
  device_id: string | null;
  wa_message_id: string | null;
  wa_chat_id: string | null;
  customer_name: string | null;
  customer_phone: string | null;
  customer_note: string | null;
  file_name: string;
  file_mime: string;
  file_size_bytes: string;
  file_object_key: string;
  detected_page_count: number;
  paper_size: PrintPricingRuleRow['paper_size'];
  color_mode: PrintPricingRuleRow['color_mode'];
  quality: 'draft' | 'normal' | 'high';
  copies: number;
  orientation: 'auto' | 'portrait' | 'landscape';
  fit: 'contain' | 'cover' | 'stretch';
  borderless: boolean;
  duplex: boolean;
  page_range: string | null;
  pages_to_print: number;
  unit_price_per_page: string;
  discount_amount: string;
  total_price: string;
  status: PrintJobStatus;
  reject_reason: string | null;
  ipp_job_id: number | null;
  error_message: string | null;
  finance_account_id: string | null;
  finance_transaction_id: string | null;
  finance_posted_at: string | null;
  approved_by: string | null;
  approved_at: string | null;
  printed_at: string | null;
  file_deleted_at: string | null;
  created_by: string | null;
  created_at: string;
  updated_at: string;
}

export interface PrintJobsSummary {
  pending_approval: number;
  queued: number;
  printing: number;
  failed: number;
  printed_today: number;
  revenue_today: string;
}

export interface PrintJobsResponse {
  jobs: PrintJobRow[];
  summary: PrintJobsSummary;
}

export type WebsiteOrderServiceType = 'website' | 'mobile' | 'maintenance';

export interface WebsiteOrderRow {
  id: string;
  customer_name: string;
  whatsapp: string;
  description: string;
  service_type: WebsiteOrderServiceType;
  created_at: string;
}

export interface WebsiteOrdersResponse {
  orders: WebsiteOrderRow[];
  has_more: boolean;
}

export const erpApi = {
  fetchMe: () => apiFetch<MeResponse>('/api/me'),

  finance: {
    accounts: () => apiFetch<{ accounts: FinanceAccount[] }>('/api/finance/accounts'),
    createAccount: (body: {
      name: string;
      type: FinanceAccount['type'];
      account_number?: string | null;
      initial_balance: number;
    }) =>
      apiFetch<{ account: FinanceAccount }>('/api/finance/accounts', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    categories: () => apiFetch<{ categories: FinanceCategory[] }>('/api/finance/categories'),
    createCategory: (body: { name: string; kind: 'income' | 'expense' }) =>
      apiFetch<{ category: FinanceCategory }>('/api/finance/categories', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    transactions: () => apiFetch<{ transactions: FinanceTransaction[] }>('/api/finance/transactions'),
    createTransaction: (body: {
      account_id: string;
      target_account_id?: string | null;
      category_id?: string | null;
      type: 'income' | 'expense' | 'transfer';
      amount: number;
      description: string;
      receipt_object_key?: string | null;
      status?: 'pending' | 'posted';
    }) =>
      apiFetch<{ transaction: FinanceTransaction; txid: string }>('/api/finance/transactions', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    approveTransaction: (id: string) =>
      apiFetch<{ transaction: { id: string; status: string } }>(
        `/api/finance/transactions/${id}/approve`,
        { method: 'POST' },
      ),
    voidTransaction: (id: string) =>
      apiFetch<{ transaction: { id: string; status: string } }>(
        `/api/finance/transactions/${id}/void`,
        { method: 'POST' },
      ),
    invoicePdf: (id: string) =>
      apiFetch<{ object_key: string; download_url: string }>(
        `/api/finance/transactions/${id}/invoice-pdf`,
      ),
    summary: () => apiFetch<FinanceSummary>('/api/finance/summary'),
    obligations: () => apiFetch<{ obligations: FinanceObligation[] }>('/api/finance/obligations'),
    createObligation: (body: {
      kind: 'receivable' | 'payable';
      counterparty_name: string;
      amount: number;
      due_date?: string | null;
      note?: string | null;
    }) =>
      apiFetch<{ obligation: FinanceObligation }>('/api/finance/obligations', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    payObligation: (
      id: string,
      body: {
        account_id: string;
        amount: number;
        receipt_object_key?: string | null;
        note?: string | null;
      },
    ) =>
      apiFetch<{ obligation: FinanceObligation; transaction: FinanceTransaction }>(
        `/api/finance/obligations/${id}/pay`,
        { method: 'POST', body: JSON.stringify(body) },
      ),
    posCatalog: () => apiFetch<PosCatalogResponse>('/api/finance/pos/catalog'),
    createPosCatalogItem: (body: PosCatalogItemCreateInput) =>
      apiFetch<{
        item: PosCatalogProduct;
        stocks_by_warehouse: Record<string, number>;
        total_stock: number;
      }>('/api/finance/pos/catalog/items', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updatePosCatalogItem: (id: string, body: PosCatalogItemUpdateInput) =>
      apiFetch<{
        item: PosCatalogProduct;
        stocks_by_warehouse: Record<string, number>;
        total_stock: number;
      }>(`/api/finance/pos/catalog/items/${id}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
    deletePosCatalogItem: (id: string) =>
      apiFetch<{ deleted: boolean; mode: 'hard' | 'archived'; id: string }>(
        `/api/finance/pos/catalog/items/${id}`,
        { method: 'DELETE' },
      ),
    posSales: (params?: { status?: string; payment_method?: string; limit?: number }) => {
      const qs = new URLSearchParams();
      if (params?.status) qs.set('status', params.status);
      if (params?.payment_method) qs.set('payment_method', params.payment_method);
      if (params?.limit) qs.set('limit', String(params.limit));
      const suffix = qs.toString() ? `?${qs.toString()}` : '';
      return apiFetch<PosSalesResponse>(`/api/finance/pos/sales${suffix}`);
    },
    /** Opens a QRIS payment for `amount`: the QR carries that exact amount. 503 without a shop QRIS. */
    openQrisPayment: (amount: number) =>
      apiFetch<QrisPayment & { qris: string; merchant_name: string | null }>('/api/finance/pos/qris-payments', {
        method: 'POST',
        body: JSON.stringify({ amount }),
      }),
    qrisPayment: (id: string) => apiFetch<QrisPayment>(`/api/finance/pos/qris-payments/${encodeURIComponent(id)}`),
    cancelQrisPayment: (id: string) =>
      apiFetch<QrisPayment>(`/api/finance/pos/qris-payments/${encodeURIComponent(id)}/cancel`, { method: 'POST' }),
    createPosSale: (body: {
      /** The QRIS payment that paid this sale. */
      qris_payment_id?: string | null;
      warehouse_id?: string | null;
      account_id: string;
      customer_name?: string | null;
      payment_method: PosPaymentMethod;
      discount_type?: PosDiscountType;
      discount_value?: number;
      tax_percent?: number;
      paid_amount?: number | null;
      note?: string | null;
      items: Array<{
        inventory_item_id?: string | null;
        sku?: string | null;
        item_name: string;
        unit: string;
        qty: number;
        unit_price: number;
      }>;
    }) =>
      apiFetch<{
        sale: PosSaleRow;
        txid: string;
        low_stock_alerts: Array<{ name: string; sku: string; qty: number }>;
      }>('/api/finance/pos/sales', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    posReceiptPdf: (id: string) =>
      apiFetch<{ object_key: string; download_url: string }>(
        `/api/finance/pos/sales/${id}/receipt-pdf`,
      ),
    voidPosSale: (id: string, reason?: string | null) =>
      apiFetch<{ sale: PosSaleRow }>(`/api/finance/pos/sales/${id}/void`, {
        method: 'POST',
        body: JSON.stringify({ reason: reason ?? null }),
      }),
    createWorkOrder: (body: WorkOrderCreateInput) =>
      apiFetch<WorkOrderPaidResponse>('/api/finance/pos/work-orders', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    invoiceWorkOrder: (
      id: string,
      body: {
        lines: WorkOrderLineInput[];
        parts: Array<{ inventory_item_id: string; qty: number }>;
        checkout?: WorkOrderCheckoutInput | null;
      },
    ) =>
      apiFetch<WorkOrderPaidResponse>(`/api/finance/pos/work-orders/${id}/invoice`, {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    setWorkOrderStatus: (id: string, status: 'in_progress' | 'ready' | 'cancelled', cancel_reason?: string | null) =>
      apiFetch<{ work_order: WorkOrderRow }>(`/api/finance/pos/work-orders/${id}/status`, {
        method: 'POST',
        body: JSON.stringify({ status, cancel_reason: cancel_reason ?? null }),
      }),
    workOrder: (id: string) =>
      apiFetch<{ work_order: WorkOrderRow }>(`/api/finance/pos/work-orders/${id}`),
    workOrders: (status: string, offset = 0) =>
      apiFetch<{ work_orders: WorkOrderRow[]; has_more: boolean }>(
        `/api/finance/pos/work-orders?status=${encodeURIComponent(status)}&limit=30&offset=${offset}`,
      ),
    modifierGroups: () =>
      apiFetch<{ groups: PosModifierGroup[] }>('/api/finance/pos/modifier-groups'),
    updateModifierOption: (
      id: string,
      body: {
        name?: string;
        amount?: number;
        percent_bp?: number;
        extra_minutes?: number;
        difficulty_points?: number;
        is_active?: boolean;
      },
    ) =>
      apiFetch<{ option: PosModifierOption }>(`/api/finance/pos/modifier-options/${id}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
  },

  inventory: {
    warehouses: () => apiFetch<{ warehouses: Warehouse[] }>('/api/inventory/warehouses'),
    createWarehouse: (body: { name: string; address?: string | null; is_default?: boolean }) =>
      apiFetch<{ warehouse: Warehouse }>('/api/inventory/warehouses', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    items: () => apiFetch<{ items: InventoryItem[] }>('/api/inventory/items'),
    createItem: (body: {
      sku: string;
      barcode?: string | null;
      name: string;
      unit: string;
      cost_price: number;
      sell_price: number;
      min_stock: number;
      image_object_key?: string | null;
    }) =>
      apiFetch<{ item: InventoryItem }>('/api/inventory/items', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    stocks: () => apiFetch<{ stocks: InventoryStockRow[] }>('/api/inventory/stocks'),
    movements: () => apiFetch<{ movements: StockMovementRow[] }>('/api/inventory/movements'),
    createMovement: (body: {
      item_id: string;
      warehouse_id: string;
      target_warehouse_id?: string | null;
      movement_type: 'in' | 'out' | 'adjustment' | 'transfer';
      qty: number;
      unit_cost?: number;
      note?: string | null;
    }) =>
      apiFetch<{ qty: number; low_stock_alert: boolean }>('/api/inventory/movements', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    suppliers: () => apiFetch<{ suppliers: SupplierRow[] }>('/api/inventory/suppliers'),
    createSupplier: (body: {
      name: string;
      email?: string | null;
      phone?: string | null;
      address?: string | null;
    }) =>
      apiFetch<{ supplier: SupplierRow }>('/api/inventory/suppliers', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    purchaseOrders: () =>
      apiFetch<{ purchase_orders: PurchaseOrderRow[] }>('/api/inventory/purchase-orders'),
    createPurchaseOrder: (body: {
      supplier_id: string;
      warehouse_id: string;
      total_amount: number;
      note?: string | null;
    }) =>
      apiFetch<{ purchase_order: PurchaseOrderRow }>('/api/inventory/purchase-orders', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    receivePurchaseOrder: (
      id: string,
      items: Array<{ item_id: string; qty: number; unit_cost?: number }>,
    ) =>
      apiFetch<{ purchase_order: PurchaseOrderRow }>(
        `/api/inventory/purchase-orders/${id}/receive`,
        {
          method: 'POST',
          body: JSON.stringify({ items }),
        },
      ),
  },

  attendance: {
    offices: () => apiFetch<{ offices: OfficeLocation[] }>('/api/attendance/offices'),
    createOffice: (body: {
      name: string;
      latitude: number;
      longitude: number;
      radius_meters: number;
      work_start_time: string;
      work_end_time: string;
    }) =>
      apiFetch<{ office: OfficeLocation }>('/api/attendance/offices', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateOffice: (
      id: string,
      body: Partial<{
        name: string;
        latitude: number;
        longitude: number;
        radius_meters: number;
        work_start_time: string;
        work_end_time: string;
      }>,
    ) =>
      apiFetch<{ office: OfficeLocation }>(`/api/attendance/offices/${id}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
    records: () => apiFetch<{ records: AttendanceRecord[] }>('/api/attendance/records'),
    faceStatus: () => apiFetch<FaceStatusResponse>('/api/attendance/face-status'),
    fetchFaceReferenceBlob: async (timeoutMs = 15_000) => {
      if (!API_BASE_URL) {
        throw new ApiError(500, 'VITE_API_BASE_URL belum dikonfigurasi.');
      }
      const controller = new AbortController();
      const timeoutId = setTimeout(() => {
        controller.abort();
      }, timeoutMs);
      const timeoutError = () =>
        new ApiError(
          408,
          'Waktu unduh foto referensi wajah habis. Periksa koneksi lalu coba lagi.',
        );
      try {
        const perform = async (forceRefresh: boolean) => {
          const token = await getAccessToken(forceRefresh);
          if (controller.signal.aborted) {
            throw timeoutError();
          }
          return fetch(`${API_BASE_URL}/api/attendance/face-reference-image`, {
            headers: {
              'X-Platform': 'web',
              ...(token ? { Authorization: `Bearer ${token}` } : {}),
            },
            signal: controller.signal,
          });
        };
        let res = await perform(false);
        if (res.status === 401) {
          clearAccessTokenCache();
          res = await perform(true);
        }
        if (!res.ok) {
          throw new ApiError(res.status, 'Gagal mengunduh foto referensi wajah.');
        }
        return await res.blob();
      } catch (err) {
        if (err instanceof ApiError) {
          throw err;
        }
        if (
          controller.signal.aborted ||
          (err instanceof DOMException && err.name === 'AbortError') ||
          (err instanceof Error && err.name === 'AbortError')
        ) {
          throw timeoutError();
        }
        throw err;
      } finally {
        clearTimeout(timeoutId);
      }
    },
    enrollFace: (body: {
      face_model: FaceModel;
      face_descriptor: number[];
      face_samples?: number[][];
      enrollment_poses?: string[];
      selfie_object_key: string;
      derived_from_reference?: boolean;
      replace?: boolean;
    }) =>
      apiFetch<{
        enrolled: boolean;
        enrolled_at: string;
        models: FaceModel[];
        sample_count?: number;
        poses?: string[];
        is_multi_pose?: boolean;
      }>(
        '/api/attendance/face-enroll',
        { method: 'POST', body: JSON.stringify(body) },
      ),
    deleteMyFace: () =>
      apiFetch<{ ok: boolean; enrolled: boolean }>('/api/attendance/face-enroll', {
        method: 'DELETE',
      }),
    verifyFace: (face_model: FaceModel, face_descriptor: number[]) =>
      apiFetch<FaceVerifyResponse>('/api/attendance/face-verify', {
        method: 'POST',
        body: JSON.stringify({ face_model, face_descriptor }),
      }),
    clockIn: (body: {
      office_id: string;
      latitude: number;
      longitude: number;
      selfie_object_key?: string | null;
      qr_token?: string | null;
      verification_method?: 'biometric' | 'face_scan' | 'qr' | 'selfie';
      biometric_verified?: boolean;
      face_model?: FaceModel | null;
      face_descriptor?: number[] | null;
      device_info?: AttendanceDeviceInfo;
      note?: string | null;
    }) =>
      apiFetch<{ record: AttendanceRecord; distance_meters: number }>(
        '/api/attendance/clock-in',
        { method: 'POST', body: JSON.stringify(body) },
      ),
    clockOut: (body: {
      latitude?: number;
      longitude?: number;
      selfie_object_key?: string | null;
      qr_token?: string | null;
      verification_method?: 'biometric' | 'face_scan' | 'qr' | 'selfie';
      biometric_verified?: boolean;
      face_model?: FaceModel | null;
      face_descriptor?: number[] | null;
      device_info?: AttendanceDeviceInfo;
      note?: string | null;
    }) =>
      apiFetch<{ record: AttendanceRecord }>('/api/attendance/clock-out', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    requestLeave: (body: { attendance_date: string; status: 'leave' | 'sick'; note: string }) =>
      apiFetch<{ record: AttendanceRecord }>('/api/attendance/leave', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    approveAttendance: (id: string, decision: 'approved' | 'rejected', note?: string) =>
      apiFetch<{ record: AttendanceRecord }>(`/api/attendance/${id}/approve`, {
        method: 'POST',
        body: JSON.stringify({ decision, note }),
      }),
  },

  payroll: {
    runs: () => apiFetch<{ runs: PayrollRunRow[] }>('/api/payroll/runs'),
    runDetail: (id: string) =>
      apiFetch<{ run: PayrollRunRow; items: PayrollItemRow[] }>(`/api/payroll/runs/${id}`),
    createRun: (body: { period_start: string; period_end: string }) =>
      apiFetch<{ run: PayrollRunRow; items: PayrollItemRow[] }>('/api/payroll/runs', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateItem: (
      runId: string,
      itemId: string,
      body: { allowances?: number; overtime_pay?: number; deductions?: number },
    ) =>
      apiFetch<{ item: PayrollItemRow }>(`/api/payroll/runs/${runId}/items/${itemId}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
    approveRun: (id: string) =>
      apiFetch<{ run: PayrollRunRow }>(`/api/payroll/runs/${id}/approve`, { method: 'POST' }),
    payRun: (id: string, finance_account_id: string) =>
      apiFetch<{ run: PayrollRunRow; finance_transaction_id: string | null }>(
        `/api/payroll/runs/${id}/pay`,
        {
          method: 'POST',
          body: JSON.stringify({ finance_account_id }),
        },
      ),
    slipUrl: (itemId: string) =>
      apiFetch<{ object_key: string; download_url: string }>(
        `/api/payroll/items/${itemId}/slip-url`,
      ),
  },

  rbac: {
    roles: () => apiFetch<{ roles: RoleWithPermissions[] }>('/api/rbac/roles'),
    permissions: () => apiFetch<{ permissions: RolePermission[] }>('/api/rbac/permissions'),
    updateRolePermissions: (roleId: string, permission_ids: string[]) =>
      apiFetch<{ ok: boolean; count: number }>(`/api/rbac/roles/${roleId}/permissions`, {
        method: 'PUT',
        body: JSON.stringify({ permission_ids }),
      }),
    employees: () => apiFetch<{ employees: EmployeeRow[] }>('/api/rbac/employees'),
    createEmployee: (body: {
      employee_code: string;
      full_name: string;
      email: string;
      username?: string | null;
      phone?: string | null;
      role_id: string;
      base_salary: number;
      issue_claim_code?: boolean;
    }) =>
      apiFetch<{ employee: EmployeeRow; claim_code?: string }>('/api/rbac/employees', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateEmployee: (
      id: string,
      body: {
        employee_code?: string;
        email?: string;
        full_name?: string;
        username?: string | null;
        phone?: string | null;
        role_id?: string;
        base_salary?: number;
        is_active?: boolean;
      },
    ) =>
      apiFetch<{ employee: EmployeeRow }>(`/api/rbac/employees/${id}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
    generateClaimCode: (id: string) =>
      apiFetch<{ code: string; email: string; full_name: string }>(
        `/api/rbac/employees/${id}/claim-code`,
        { method: 'POST' },
      ),
    unlinkAuth: (id: string, issue_claim_code = true) =>
      apiFetch<{ ok: boolean; employee: EmployeeRow; claim_code?: string }>(
        `/api/rbac/employees/${id}/unlink-auth`,
        {
          method: 'POST',
          body: JSON.stringify({ issue_claim_code }),
        },
      ),
    deleteEmployee: (id: string) =>
      apiFetch<{ ok: boolean; mode: 'deleted'; employee_id: string }>(
        `/api/rbac/employees/${id}`,
        { method: 'DELETE' },
      ),
    resetEmployeeFace: (id: string) =>
      apiFetch<{ ok: boolean; id: string }>(`/api/rbac/employees/${id}/face`, {
        method: 'DELETE',
      }),
    auditLogs: (moduleFilter?: string) => {
      const qs = moduleFilter ? `?module=${encodeURIComponent(moduleFilter)}` : '';
      return apiFetch<{ audit_logs: AuditLogRow[] }>(`/api/rbac/audit-logs${qs}`);
    },
    resetDataPreview: () => apiFetch<SystemResetPreviewResponse>('/api/rbac/system/reset-preview'),
    resetAllData: (confirm_phrase: string) =>
      apiFetch<SystemResetResultResponse>('/api/rbac/system/reset-data', {
        method: 'POST',
        body: JSON.stringify({ confirm_phrase }),
      }),
  },

  storage: {
    presignUpload: (body: {
      category:
        | 'receipt'
        | 'selfie'
        | 'product'
        | 'avatar'
        | 'release'
        | 'portfolio'
        | 'blog'
        | 'print-jobs';
      filename: string;
      content_type: string;
    }) =>
      apiFetch<{ object_key: string; upload_url: string; expires_in: number }>(
        '/api/storage/presign-upload',
        { method: 'POST', body: JSON.stringify(body) },
      ),
    presignDownload: (object_key: string) =>
      apiFetch<{ object_key: string; download_url: string; expires_in: number }>(
        '/api/storage/presign-download',
        { method: 'POST', body: JSON.stringify({ object_key }) },
      ),
  },

  portfolio: {
    list: (params?: { status?: 'all' | 'published' | 'draft'; category?: string; q?: string }) => {
      const qs = new URLSearchParams();
      if (params?.status && params.status !== 'all') qs.set('status', params.status);
      if (params?.category && params.category !== 'all') qs.set('category', params.category);
      if (params?.q?.trim()) qs.set('q', params.q.trim());
      const suffix = qs.toString() ? `?${qs.toString()}` : '';
      return apiFetch<{ items: PortfolioProjectRow[] }>(`/api/portfolio${suffix}`);
    },
    create: (body: CreatePortfolioPayload) =>
      apiFetch<{ item: PortfolioProjectRow }>('/api/portfolio', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    update: (id: string, body: UpdatePortfolioPayload) =>
      apiFetch<{ item: PortfolioProjectRow }>(`/api/portfolio/${id}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
    remove: (id: string) =>
      apiFetch<{ ok: boolean; id: string }>(`/api/portfolio/${id}`, {
        method: 'DELETE',
      }),
    captureDemo: (body: {
      demo_url: string;
      variants?: Array<'desktop' | 'mobile'>;
      include_subpage?: boolean;
      include_og_image?: boolean;
    }) =>
      apiFetch<CapturePortfolioDemoResponse>('/api/portfolio/capture-demo', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
  },

  websiteOrders: {
    list: (offset: number) => apiFetch<WebsiteOrdersResponse>(websiteOrdersPath(offset)),
  },

  blog: {
    list: (params?: { status?: 'all' | BlogPostStatus; category?: string; q?: string }) => {
      const qs = new URLSearchParams();
      if (params?.status && params.status !== 'all') qs.set('status', params.status);
      if (params?.category && params.category !== 'all') qs.set('category', params.category);
      if (params?.q?.trim()) qs.set('q', params.q.trim());
      const suffix = qs.toString() ? `?${qs.toString()}` : '';
      return apiFetch<{ items: BlogPostRow[] }>(`/api/blog${suffix}`);
    },
    get: (id: string) => apiFetch<{ item: BlogPostRow }>(`/api/blog/${id}`),
    create: (body: BlogPostUpsertPayload) =>
      apiFetch<{ item: BlogPostRow }>('/api/blog', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    update: (id: string, body: Partial<BlogPostUpsertPayload>) =>
      apiFetch<{ item: BlogPostRow }>(`/api/blog/${id}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
    remove: (id: string) =>
      apiFetch<{ ok: boolean; id: string }>(`/api/blog/${id}`, {
        method: 'DELETE',
      }),
  },

  ai: {
    getConfig: () => apiFetch<AiConfigResponse>('/api/ai/config'),
    updateConfig: (body: UpdateAiConfigPayload) =>
      apiFetch<{ config: AiFeatureConfigView }>('/api/ai/config', {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    test: (body: { feature_key: AiFeatureKey; prompt: string }) =>
      apiFetch<AiTestResponse>('/api/ai/test', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    logs: (params?: { feature?: 'all' | AiFeatureKey; limit?: number }) => {
      const qs = new URLSearchParams();
      if (params?.feature && params.feature !== 'all') qs.set('feature', params.feature);
      if (params?.limit) qs.set('limit', String(params.limit));
      const suffix = qs.toString() ? `?${qs.toString()}` : '';
      return apiFetch<AiLogsResponse>(`/api/ai/logs${suffix}`);
    },
    portfolioAutofill: (body: PortfolioAutofillRequest) =>
      apiFetch<PortfolioAutofillResponse>('/api/ai/portfolio-autofill', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    models: (feature?: AiFeatureKey) =>
      apiFetch<AiRouterModelsResponse>(
        `/api/ai/models${feature ? `?feature=${encodeURIComponent(feature)}` : ''}`,
      ),
    blogAutofill: (body: BlogAutofillRequest) =>
      apiFetch<BlogAutofillResponse>('/api/ai/blog-autofill', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    blogCover: (body: BlogCoverRequest) =>
      apiFetch<BlogCoverResponse>('/api/ai/blog-cover', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
  },

  printer: {
    devices: () => apiFetch<{ devices: PrintDeviceRow[] }>('/api/print/devices'),
    registerDevice: (body: {
      device_name: string;
      host?: string | null;
      mdns_host?: string | null;
      model?: string | null;
    }) =>
      apiFetch<{ device: PrintDeviceRow; agent_token: string }>('/api/print/devices', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    rotateDeviceToken: (id: string) =>
      apiFetch<{ device: PrintDeviceRow; agent_token: string }>(
        `/api/print/devices/${id}/rotate-token`,
        { method: 'POST' },
      ),
    updateDevice: (
      id: string,
      body: {
        device_name?: string;
        host?: string | null;
        mdns_host?: string | null;
        model?: string;
        is_active?: boolean;
        dry_run_mode?: boolean;
      },
    ) =>
      apiFetch<{ device: PrintDeviceRow }>(`/api/print/devices/${id}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
    deleteDevice: (id: string) =>
      apiFetch<{ ok: boolean; id: string }>(`/api/print/devices/${id}`, {
        method: 'DELETE',
      }),
    whatsappAction: (
      id: string,
      body: {
        action: 'connect_qr' | 'reset_qr' | 'pair_link_code' | 'logout_wa';
        phone?: string | null;
      },
    ) =>
      apiFetch<{ device: PrintDeviceRow; queued_command: string }>(
        `/api/print/devices/${id}/whatsapp`,
        {
          method: 'POST',
          body: JSON.stringify(body),
        },
      ),
    wifiAction: (
      id: string,
      body: {
        action: 'scan_wifi' | 'configure_wifi';
        ssid?: string;
        password?: string | null;
        security_mode?: 'wpa2' | 'wpa' | 'open';
        printer_pin?: string | null;
      },
    ) =>
      apiFetch<{ device: PrintDeviceRow; queued_command: string }>(
        `/api/print/devices/${id}/wifi`,
        {
          method: 'POST',
          body: JSON.stringify(body),
        },
      ),
    maintenance: (id: string) =>
      apiFetch<PrintMaintenanceOverview>(`/api/print/devices/${id}/maintenance`),
    requestMaintenance: (id: string, body: { action: PrintMaintenanceAction; request_id: string }) =>
      apiFetch<{ run: PrintMaintenanceRun }>(`/api/print/devices/${id}/maintenance`, {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    pricing: () => apiFetch<{ pricing_rules: PrintPricingRuleRow[] }>('/api/print/pricing'),
    upsertPricing: (body: {
      paper_size: PrintPricingRuleRow['paper_size'];
      color_mode: PrintPricingRuleRow['color_mode'];
      price_per_page: string | number;
      duplex_discount_per_page?: string | number;
      is_active?: boolean;
    }) =>
      apiFetch<{ pricing_rule: PrintPricingRuleRow }>('/api/print/pricing', {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    jobs: (params?: { status?: string; source?: string; q?: string; limit?: number }) => {
      const qs = new URLSearchParams();
      if (params?.status && params.status !== 'all') qs.set('status', params.status);
      if (params?.source && params.source !== 'all') qs.set('source', params.source);
      if (params?.q?.trim()) qs.set('q', params.q.trim());
      if (params?.limit) qs.set('limit', String(params.limit));
      const suffix = qs.toString() ? `?${qs.toString()}` : '';
      return apiFetch<PrintJobsResponse>(`/api/print/jobs${suffix}`);
    },
    jobDetail: (id: string) =>
      apiFetch<{ job: PrintJobRow; download_url: string | null }>(`/api/print/jobs/${id}`),
    createManualJob: (body: {
      file_name: string;
      file_mime: string;
      file_size_bytes: number | string;
      file_object_key: string;
      detected_page_count?: number;
      customer_name?: string | null;
      customer_phone?: string | null;
      customer_note?: string | null;
      paper_size?: PrintPricingRuleRow['paper_size'];
      color_mode?: PrintPricingRuleRow['color_mode'];
      quality?: PrintJobRow['quality'];
      copies?: number;
      orientation?: PrintJobRow['orientation'];
      fit?: PrintJobRow['fit'];
      borderless?: boolean;
      duplex?: boolean;
      page_range?: string | null;
      discount_amount?: string | number;
      auto_approve?: boolean;
      auto_post_finance?: boolean;
      finance_account_id?: string | null;
      device_id?: string | null;
      source?: 'manual_web' | 'manual_mobile';
    }) =>
      apiFetch<{ job: PrintJobRow }>('/api/print/jobs/manual', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateJobOptions: (
      id: string,
      body: {
        paper_size?: PrintPricingRuleRow['paper_size'];
        color_mode?: PrintPricingRuleRow['color_mode'];
        quality?: PrintJobRow['quality'];
        copies?: number;
        orientation?: PrintJobRow['orientation'];
        fit?: PrintJobRow['fit'];
        borderless?: boolean;
        duplex?: boolean;
        page_range?: string | null;
        discount_amount?: string | number;
        detected_page_count?: number;
      },
    ) =>
      apiFetch<{ job: PrintJobRow }>(`/api/print/jobs/${id}/options`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
    approveJob: (
      id: string,
      body?: {
        paper_size?: PrintPricingRuleRow['paper_size'];
        color_mode?: PrintPricingRuleRow['color_mode'];
        quality?: PrintJobRow['quality'];
        copies?: number;
        orientation?: PrintJobRow['orientation'];
        fit?: PrintJobRow['fit'];
        borderless?: boolean;
        duplex?: boolean;
        page_range?: string | null;
        discount_amount?: string | number;
        device_id?: string | null;
        auto_post_finance?: boolean;
        finance_account_id?: string | null;
      },
    ) =>
      apiFetch<{ job: PrintJobRow }>(`/api/print/jobs/${id}/approve`, {
        method: 'POST',
        body: JSON.stringify(body ?? {}),
      }),
    rejectJob: (id: string, reason: string) =>
      apiFetch<{ job: PrintJobRow }>(`/api/print/jobs/${id}/reject`, {
        method: 'POST',
        body: JSON.stringify({ reason }),
      }),
    reprintJob: (id: string, body?: { device_id?: string | null }) =>
      apiFetch<{ job: PrintJobRow }>(`/api/print/jobs/${id}/reprint`, {
        method: 'POST',
        ...(body ? { body: JSON.stringify(body) } : {}),
      }),
    postFinance: (id: string, finance_account_id: string) =>
      apiFetch<{ job: PrintJobRow; account_balance: string }>(
        `/api/print/jobs/${id}/post-finance`,
        {
          method: 'POST',
          body: JSON.stringify({ finance_account_id }),
        },
      ),
    deleteJobFile: (id: string) =>
      apiFetch<{ job: PrintJobRow }>(`/api/print/jobs/${id}/file`, {
        method: 'DELETE',
      }),
  },

  realtime: {
    seal: (feed: RealtimeFeed) =>
      apiFetch<{
        mode: string;
        channel: string;
        stream_path: string;
        ticket: string;
        expires_in: number;
      }>('/api/realtime/seal', {
        method: 'POST',
        body: JSON.stringify({ feed }),
      }),
  },

  notifications: {
    list: (limit = 30) =>
      apiFetch<NotificationsResponse>(`/api/notifications?limit=${limit}`),
    unreadCount: () => apiFetch<{ unread: number }>('/api/notifications/unread-count'),
    registerToken: (body: { token: string; platform: 'web' | 'flutter' }) =>
      apiFetch<{ registered: boolean }>('/api/notifications/tokens', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    unregisterToken: (token: string) =>
      apiFetch<{ unregistered: number }>('/api/notifications/tokens/unregister', {
        method: 'POST',
        body: JSON.stringify({ token }),
      }),
    markRead: (id: string) =>
      apiFetch<{ marked: number }>(`/api/notifications/${id}/read`, {
        method: 'POST',
      }),
    markAllRead: () =>
      apiFetch<{ marked: number }>('/api/notifications/read-all', {
        method: 'POST',
      }),
  },

  profile: {
    previewClaimCode: (code: string) =>
      publicApiFetch<ClaimPreviewResponse>('/api/auth/claim-preview', {
        method: 'POST',
        body: JSON.stringify({ code: code.trim().toUpperCase() }),
      }),
    activateAccount: (body: { code: string; password: string; username?: string }) =>
      publicApiFetch<{
        activated: boolean;
        email: string;
        employee_id: string;
        employee_code: string;
      }>('/api/auth/activate-account', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    claimAccount: (code: string) =>
      apiFetch<{ claimed: boolean; employee_code: string }>('/api/auth/claim', {
        method: 'POST',
        body: JSON.stringify({ code }),
      }),
    lookupUsername: (username: string) =>
      publicApiFetch<{ email: string | null }>('/api/auth/username-lookup', {
        method: 'POST',
        body: JSON.stringify({ username }),
      }),
    setUsername: (username: string) =>
      apiFetch<{ username: string | null }>('/api/me/username', {
        method: 'POST',
        body: JSON.stringify({ username }),
      }),
    summary: () => apiFetch<ProfileSummaryResponse>('/api/me/profile-summary'),
    updateProfile: (body: {
      full_name?: string;
      username?: string | null;
      phone?: string | null;
      avatar_object_key?: string | null;
    }) =>
      apiFetch<{ employee: EmployeeProfile; avatar_url: string | null }>('/api/me/profile', {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
  },

  app: {
    checkVersion: (
      platform: 'web' | 'android' = 'web',
      currentVersion = WEB_APP_VERSION,
      currentBuild = WEB_APP_BUILD_NUMBER,
    ) => {
      const qs = new URLSearchParams({
        platform,
        current_version: currentVersion,
        current_build: String(currentBuild),
      });
      return publicApiFetch<AppVersionCheckResponse>(`/api/app/version?${qs.toString()}`);
    },
    changelog: (platform: 'web' | 'android' = 'web') =>
      publicApiFetch<{ platform: 'web' | 'android'; releases: AppReleaseRow[] }>(
        `/api/app/changelog?platform=${encodeURIComponent(platform)}`,
      ),
    androidDownloadHref: (build?: number) =>
      `${API_BASE_URL}/api/app/download/android${build ? `?build=${build}` : ''}`,
    publishRelease: (body: {
      platform: 'web' | 'android';
      version: string;
      build_number: number;
      title: string;
      changelog: string[];
      download_url?: string | null;
      file_object_key?: string | null;
      file_size_bytes?: number | string | null;
      file_sha256?: string | null;
      is_mandatory?: boolean;
    }) =>
      apiFetch<{
        release: AppReleaseRow;
        notification?: {
          recipients: number;
          push: { claimed: number; sent: number; failed: number; deadTokensRemoved: number };
        };
      }>('/api/app/releases', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    notifyRelease: (id: string) =>
      apiFetch<{
        ok: boolean;
        release_id: string;
        recipients: number;
        push: { claimed: number; sent: number; failed: number; deadTokensRemoved: number };
      }>(`/api/app/releases/${id}/notify`, {
        method: 'POST',
      }),
    deleteRelease: (id: string) =>
      apiFetch<{ ok: boolean; id: string }>(`/api/app/releases/${id}`, {
        method: 'DELETE',
      }),
  },
};

export async function uploadFileViaPresign(
  category:
    | 'receipt'
    | 'selfie'
    | 'product'
    | 'avatar'
    | 'release'
    | 'portfolio'
    | 'blog'
    | 'print-jobs',
  file: File,
): Promise<string> {
  const contentType = file.type || 'application/octet-stream';
  const presign = await erpApi.storage.presignUpload({
    category,
    filename: file.name,
    content_type: contentType,
  });

  const putRes = await fetch(presign.upload_url, {
    method: 'PUT',
    headers: { 'Content-Type': contentType },
    body: file,
  });
  if (!putRes.ok) {
    throw new Error(`Upload file ke storage gagal (HTTP ${putRes.status}).`);
  }
  return presign.object_key;
}
