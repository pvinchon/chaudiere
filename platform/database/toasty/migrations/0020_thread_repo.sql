ALTER TABLE "threads" ADD COLUMN "repo" TEXT;
UPDATE "threads" SET "repo" = split_part("issue_id", '#', 1);
ALTER TABLE "threads" ALTER COLUMN "repo" SET NOT NULL;
