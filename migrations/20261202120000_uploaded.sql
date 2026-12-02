-- Each version's file as its uploader sent it, turned to lie as the stored
-- file does but otherwise untouched: its signs, lamps, trapdoors, furnaces,
-- and colours all kept, as the stored file, which the site standardizes,
-- keeps none of them. The versions list shows and downloads it. A version
-- the site makes, as with its unused blocks taken out, keeps its
-- uploader's. NULL for a version from before it was kept, which shows its
-- stored file in the colours kept with it.
ALTER TABLE build_version ADD COLUMN uploaded BLOB;
