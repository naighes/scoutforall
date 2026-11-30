-- Schema v10 (TODO/000): the name of a file of a video, as it was chosen:
-- a document of Android (`content://`) has none in its path, and it's the
-- name a file moved is found again by. Of this device, as the table.
ALTER TABLE match_video_files ADD COLUMN name TEXT;
