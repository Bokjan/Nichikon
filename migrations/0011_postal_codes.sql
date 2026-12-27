-- Where a home is, for its weather and the times of sunrise and sunset. All 7 digits, without the hyphen. NULL if
-- the owner has not given one. Only for the owner: it must not get into a log or an answer to anybody else. The
-- place is looked up in the table that the server has built in, so nothing more exact is stored.
ALTER TABLE sites ADD COLUMN postal_code text CHECK (postal_code ~ '^[0-9]{7}$');
