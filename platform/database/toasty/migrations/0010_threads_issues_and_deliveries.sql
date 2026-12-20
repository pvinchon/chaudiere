ALTER TYPE "thread_kind" RENAME TO "issue_kind";
ALTER TYPE "task_state" RENAME TO "thread_state";
ALTER TABLE "threads" RENAME TO "issues";
ALTER TABLE "issues" RENAME CONSTRAINT "threads_pkey" TO "issues_pkey";
ALTER TABLE "tasks" RENAME TO "threads";
ALTER TABLE "threads" RENAME CONSTRAINT "tasks_pkey" TO "threads_pkey";
ALTER SEQUENCE "tasks_id_seq" RENAME TO "threads_id_seq";
ALTER TABLE "threads" RENAME COLUMN "thread_id" TO "issue_id";
ALTER INDEX "index_tasks_by_thread_id" RENAME TO "index_threads_by_issue_id";
ALTER INDEX "index_tasks_by_token" RENAME TO "index_threads_by_token";
ALTER INDEX "index_tasks_by_branch" RENAME TO "index_threads_by_branch";
ALTER INDEX "index_tasks_by_pull" RENAME TO "index_threads_by_pull";
ALTER INDEX "index_tasks_by_lease_owner" RENAME TO "index_threads_by_lease_owner";
ALTER TABLE "events" RENAME TO "deliveries";
ALTER TABLE "deliveries" RENAME CONSTRAINT "events_pkey" TO "deliveries_pkey";
ALTER TABLE "comments" RENAME COLUMN "thread_id" TO "issue_id";
ALTER INDEX "index_comments_by_thread_id" RENAME TO "index_comments_by_issue_id";
ALTER TABLE "steps" RENAME COLUMN "task_id" TO "thread_id";
ALTER INDEX "index_steps_by_task_id" RENAME TO "index_steps_by_thread_id";
ALTER TABLE "state_changes" RENAME COLUMN "task_id" TO "thread_id";
ALTER INDEX "index_state_changes_by_task_id" RENAME TO "index_state_changes_by_thread_id";
DROP TRIGGER "record_task_state" ON "threads";
DROP FUNCTION "record_task_state"();
CREATE FUNCTION "record_thread_state"() RETURNS trigger AS $$
BEGIN
    IF TG_OP = 'INSERT' OR NEW."state" IS DISTINCT FROM OLD."state" THEN
        INSERT INTO "state_changes" ("thread_id", "state", "at") VALUES (NEW."id", NEW."state", clock_timestamp());
    END IF;
    RETURN NEW;
END
$$ LANGUAGE plpgsql;
CREATE TRIGGER "record_thread_state" AFTER INSERT OR UPDATE ON "threads" FOR EACH ROW EXECUTE FUNCTION "record_thread_state"();
