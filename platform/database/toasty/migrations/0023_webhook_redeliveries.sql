ALTER TABLE "threads" ADD COLUMN "ci_at" TIMESTAMPTZ(6);
ALTER TABLE "repos" DROP COLUMN "synced_from";
ALTER TABLE "repos" DROP COLUMN "catch_up";
