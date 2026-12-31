-- A unique index refuses to be created over duplicates: only the latest of two requests sharing a code is kept.
DELETE FROM "deviceCode" WHERE "rowid" NOT IN (SELECT MAX("rowid") FROM "deviceCode" GROUP BY "deviceCode");
DELETE FROM "deviceCode" WHERE "rowid" NOT IN (SELECT MAX("rowid") FROM "deviceCode" GROUP BY "userCode");

-- DropIndex
DROP INDEX "deviceCode_userCode_idx";

-- DropIndex
DROP INDEX "deviceCode_deviceCode_idx";

-- CreateIndex
CREATE UNIQUE INDEX "deviceCode_deviceCode_key" ON "deviceCode"("deviceCode");

-- CreateIndex
CREATE UNIQUE INDEX "deviceCode_userCode_key" ON "deviceCode"("userCode");
