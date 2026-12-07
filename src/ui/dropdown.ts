import {icon} from '../icons';
import {dropdownSelect as select,type DropdownSelectOptions} from '../ui-kit/controls/dropdown';

export {dropdownMenu,hasOpenDropdown,type DropdownOption,type DropdownSelectOptions} from '../ui-kit/controls/dropdown';

export function dropdownSelect(options:DropdownSelectOptions):HTMLButtonElement {
 return select(options,icon('chevron','dropdown-chevron dropdown-chevron-original'));
}
