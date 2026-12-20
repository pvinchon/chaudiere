ALTER TABLE "threads" ADD COLUMN "summary" TEXT;
CREATE TABLE "statuses" (
    "issue_id" TEXT NOT NULL,
    "comment_id" TEXT NOT NULL,
    "body" TEXT NOT NULL,
    PRIMARY KEY ("issue_id")
);
