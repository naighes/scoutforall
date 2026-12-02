-- Schema v11 (TODO/000): the identity of a file of a video, besides its
-- path: its size in bytes and its SHA-256 (64 lowercase hex digits), when
-- known. Of the file, so the same on every row with the same path. Of this
-- device, as the table.
ALTER TABLE match_video_files ADD COLUMN size INTEGER;
ALTER TABLE match_video_files ADD COLUMN sha256 TEXT;
