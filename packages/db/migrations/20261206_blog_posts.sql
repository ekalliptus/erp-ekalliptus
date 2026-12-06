-- Idempotent migration for blog_posts and RBAC blog permissions.
CREATE TABLE IF NOT EXISTS public.blog_posts (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  slug text NOT NULL UNIQUE,
  locale text NOT NULL DEFAULT 'id',
  title text NOT NULL,
  description text NOT NULL DEFAULT '',
  body_html text NOT NULL DEFAULT '',
  publish_date timestamptz NOT NULL DEFAULT now(),
  update_date timestamptz,
  category text NOT NULL DEFAULT 'Web Development',
  tags jsonb NOT NULL DEFAULT '[]'::jsonb,
  author text NOT NULL DEFAULT 'Ekalliptus Digital',
  image_key text,
  image text,
  image_alt text,
  featured boolean NOT NULL DEFAULT false,
  seo_meta_title text,
  seo_meta_description text,
  seo_noindex boolean NOT NULL DEFAULT false,
  status text NOT NULL DEFAULT 'draft',
  created_by uuid REFERENCES public.employees(id),
  updated_by uuid REFERENCES public.employees(id),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT blog_posts_status_chk CHECK (status IN ('draft', 'published')),
  CONSTRAINT blog_posts_locale_chk CHECK (locale IN ('id', 'en'))
);

CREATE INDEX IF NOT EXISTS blog_posts_pub_locale_idx
  ON public.blog_posts (status, locale, seo_noindex, publish_date DESC);

CREATE INDEX IF NOT EXISTS blog_posts_category_idx
  ON public.blog_posts (category);

CREATE INDEX IF NOT EXISTS blog_posts_tags_gin_idx
  ON public.blog_posts USING GIN (tags);

ALTER TABLE public.blog_posts ENABLE ROW LEVEL SECURITY;

INSERT INTO public.permissions (module, action)
VALUES
  ('blog', 'view'),
  ('blog', 'create'),
  ('blog', 'update'),
  ('blog', 'delete'),
  ('blog', 'approve'),
  ('blog', 'export')
ON CONFLICT (module, action) DO NOTHING;

INSERT INTO public.role_permissions (role_id, permission_id)
SELECT r.id, p.id
FROM public.roles r
CROSS JOIN public.permissions p
WHERE r.code = 'owner'
  AND p.module = 'blog'
ON CONFLICT (role_id, permission_id) DO NOTHING;
