/** From where the sky is seen, in degrees to the north and to the east. */
export interface Observer {
  readonly latitude: number;
  readonly longitude: number;
}

export const MIDDLE_OF_JAPAN: Observer = { latitude: 35.5, longitude: 137 };

export const radians = (degrees: number) => (degrees * Math.PI) / 180;
