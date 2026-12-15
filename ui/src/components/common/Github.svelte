<script>
  import { siGithub } from 'simple-icons';

  let { size = 16, class: className = '' } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="currentColor"
  class={className}
  aria-hidden="true"
>
  <path d={siGithub.path} />
</svg>
