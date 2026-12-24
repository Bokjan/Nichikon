import { BarChart as EChartsBar } from 'echarts/charts';
import { use } from 'echarts/core';
import { memo } from 'react';
import { Canvas } from './Canvas';
import { type Bars, barOption } from './option';

use([EChartsBar]);

/** Bars, for example one for each day. Loaded like the lines, with which it shares most of ECharts. */
export default memo(function BarChart(props: Bars) {
  return <Canvas content={props} optionOf={barOption} />;
});
