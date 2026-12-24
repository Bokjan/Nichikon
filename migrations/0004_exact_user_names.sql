-- User names are kept as they were typed, and a login has to match them exactly. Up to now, they were stored
-- in lower case; those stay as they are.
ALTER TABLE users
    DROP CONSTRAINT users_username_check,
    DROP CONSTRAINT users_username_key;

-- Two accounts must not differ in case alone, or somebody could pass for somebody else. Queries by name have
-- to compare lower(username) as well, to use this index.
CREATE UNIQUE INDEX users_username_lower ON users (lower(username));
