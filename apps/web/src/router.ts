import { createRouter, createWebHistory, type RouteRecordRaw } from 'vue-router';
import type { ModuleSkeletonVariant } from './components/skeletonTypes.ts';
import { isChunkLoadError, lazyRoute, tryReloadOnceForStaleChunk } from './lib/lazyWithRetry.ts';

declare module 'vue-router' {
  interface RouteMeta {
    public?: boolean;
    skeletonVariant?: ModuleSkeletonVariant;
  }
}

const routes: RouteRecordRaw[] = [
  {
    path: '/login',
    name: 'login',
    meta: { public: true },
    component: lazyRoute(() => import('./routes/LoginPage.vue')),
  },
  {
    path: '/',
    name: 'dashboard',
    meta: { skeletonVariant: 'dashboard' },
    component: lazyRoute(() => import('./routes/DashboardPage.vue')),
  },
  {
    path: '/finance',
    name: 'finance',
    meta: { skeletonVariant: 'finance' },
    component: lazyRoute(() => import('./routes/FinancePage.vue')),
  },
  {
    path: '/inventory',
    name: 'inventory',
    meta: { skeletonVariant: 'inventory' },
    component: lazyRoute(() => import('./routes/InventoryPage.vue')),
  },
  {
    path: '/attendance',
    name: 'attendance',
    meta: { skeletonVariant: 'attendance' },
    component: lazyRoute(() => import('./routes/AttendancePage.vue')),
  },
  {
    path: '/payroll',
    name: 'payroll',
    meta: { skeletonVariant: 'payroll' },
    component: lazyRoute(() => import('./routes/PayrollPage.vue')),
  },
  {
    path: '/portfolio',
    name: 'portfolio',
    meta: { skeletonVariant: 'portfolio' },
    component: lazyRoute(() => import('./routes/PortfolioPage.vue')),
  },
  {
    path: '/blog',
    name: 'blog',
    meta: { skeletonVariant: 'blog' },
    component: lazyRoute(() => import('./routes/BlogPage.vue')),
  },
  {
    path: '/website-orders',
    name: 'website-orders',
    meta: { skeletonVariant: 'website-orders' },
    component: lazyRoute(() => import('./routes/WebsiteOrdersPage.vue')),
  },
  {
    path: '/work-orders',
    name: 'work-orders',
    meta: { skeletonVariant: 'work-orders' },
    component: lazyRoute(() => import('./routes/WorkOrdersPage.vue')),
  },
  {
    path: '/printer',
    name: 'printer',
    meta: { skeletonVariant: 'printer' },
    component: lazyRoute(() => import('./routes/PrinterPage.vue')),
  },
  {
    path: '/ai',
    name: 'ai',
    meta: { skeletonVariant: 'ai' },
    component: lazyRoute(() => import('./routes/AiManagementPage.vue')),
  },
  {
    path: '/rbac',
    name: 'rbac',
    meta: { skeletonVariant: 'rbac' },
    component: lazyRoute(() => import('./routes/RbacPage.vue')),
  },
  {
    path: '/audit',
    name: 'audit',
    meta: { skeletonVariant: 'audit' },
    component: lazyRoute(() => import('./routes/AuditPage.vue')),
  },
  {
    path: '/profile',
    name: 'profile',
    meta: { skeletonVariant: 'profile' },
    component: lazyRoute(() => import('./routes/ProfilePage.vue')),
  },
  {
    path: '/:pathMatch(.*)*',
    name: 'not-found',
    component: () => import('./components/RouteNotFound.vue'),
  },
];

export const router = createRouter({
  history: createWebHistory(),
  routes,
});

router.onError((error) => {
  if (isChunkLoadError(error)) {
    tryReloadOnceForStaleChunk();
  }
});
