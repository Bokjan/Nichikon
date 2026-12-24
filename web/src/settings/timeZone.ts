/**
 * Where the devices are sold, and so where every new home is. The server knows others, and a home can have one.
 */
export const JAPAN = 'Asia/Tokyo';

export const zoneName = (timeZone: string) => (timeZone === JAPAN ? '日本' : timeZone);
