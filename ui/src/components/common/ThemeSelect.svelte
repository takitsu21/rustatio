<script>
  import Select from '$lib/components/ui/select.svelte';
  import ThemeIcon from './ThemeIcon.svelte';
  import { THEMES, groupThemes } from '$lib/themes/themeStore.svelte.js';

  let {
    id = undefined,
    value,
    themes,
    onchange = () => {},
    label = 'Theme',
    class: className = '',
    describedBy = undefined,
  } = $props();

  let groups = $derived(groupThemes(themes));
  let options = $derived(
    groups.flatMap(group =>
      group.ids.map(themeId => ({
        value: themeId,
        label: THEMES[themeId].name,
        group: group.name,
      }))
    )
  );
</script>

<Select {id} {value} {options} {label} {onchange} {describedBy} class={className}>
  {#snippet leading(option)}
    <ThemeIcon theme={option.value} />
  {/snippet}
</Select>
