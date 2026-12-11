-- Run as a superuser while connected to the platform database, before migrations.
-- Tables created later by seo_owner (through migrations) automatically get these grants.
REVOKE ALL ON SCHEMA public FROM PUBLIC;
GRANT USAGE, CREATE ON SCHEMA public TO seo_owner;
GRANT USAGE ON SCHEMA public TO seo_app, seo_worker;

ALTER DEFAULT PRIVILEGES FOR ROLE seo_owner IN SCHEMA public
    GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO seo_app, seo_worker;
ALTER DEFAULT PRIVILEGES FOR ROLE seo_owner IN SCHEMA public
    GRANT USAGE, SELECT ON SEQUENCES TO seo_app, seo_worker;
ALTER DEFAULT PRIVILEGES FOR ROLE seo_owner IN SCHEMA public
    GRANT EXECUTE ON FUNCTIONS TO seo_app, seo_worker;
